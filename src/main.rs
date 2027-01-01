#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod macro_data;

use eframe::egui;
use macro_data::{
    action_to_event, event_delay, event_to_action, is_hotkey, MacroAction, MacroDocument,
    MacroStep, MAX_STEPS,
};
use rdev::{listen, Button, Event, EventType};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::BufReader,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc,
    },
    thread,
    time::SystemTime,
};

const HOTKEYS: [&str; 7] = ["F6", "F7", "F8", "F9", "F10", "F11", "F12"];
const MAX_MACRO_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    record_hotkey: String,
    play_hotkey: String,
    stop_hotkey: String,
    record_keyboard: bool,
    record_mouse: bool,
    record_mouse_moves: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            record_hotkey: "F8".into(),
            play_hotkey: "F9".into(),
            stop_hotkey: "F10".into(),
            record_keyboard: true,
            record_mouse: true,
            record_mouse_moves: true,
        }
    }
}

enum WorkerMessage {
    Input(Event),
    ListenerError(String),
    PlaybackFinished(Result<(), String>),
}

struct MacroRecorderApp {
    document: MacroDocument,
    settings: Settings,
    receiver: Receiver<WorkerMessage>,
    sender: Sender<WorkerMessage>,
    pressed_hotkeys: HashSet<String>,
    ignored_mouse_buttons: HashSet<Button>,
    recorded_mouse_buttons: HashSet<Button>,
    app_focused: bool,
    recording: bool,
    playing: bool,
    playback_stop: Option<Arc<AtomicBool>>,
    last_recorded_at: Option<SystemTime>,
    repeat_count: String,
    status: String,
    confirm_infinite_playback: bool,
}

impl Default for MacroRecorderApp {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        let input_sender = sender.clone();
        let error_sender = sender.clone();
        let listener_result = thread::Builder::new()
            .name("macro-input-hook".into())
            .spawn(move || {
                if let Err(error) = listen(move |event| {
                    let _ = input_sender.send(WorkerMessage::Input(event));
                }) {
                    let _ = error_sender.send(WorkerMessage::ListenerError(format!("{error:?}")));
                }
            });
        let mut startup_warnings = Vec::new();
        if let Err(error) = listener_result {
            startup_warnings.push(format!("No se pudo iniciar la captura global: {error}"));
        }
        let settings = match load_settings() {
            Ok(settings) => settings,
            Err(error) => {
                startup_warnings.push(format!("No se pudieron cargar los ajustes: {error}"));
                Settings::default()
            }
        };
        let status = if startup_warnings.is_empty() {
            "Listo para grabar".into()
        } else {
            startup_warnings.join(" · ")
        };

        Self {
            document: MacroDocument::new("Mi macro"),
            settings,
            receiver,
            sender,
            pressed_hotkeys: HashSet::new(),
            ignored_mouse_buttons: HashSet::new(),
            recorded_mouse_buttons: HashSet::new(),
            app_focused: false,
            recording: false,
            playing: false,
            playback_stop: None,
            last_recorded_at: None,
            repeat_count: "1".into(),
            status,
            confirm_infinite_playback: false,
        }
    }
}

impl MacroRecorderApp {
    fn handle_worker_messages(&mut self) {
        while let Ok(message) = self.receiver.try_recv() {
            match message {
                WorkerMessage::Input(event) => self.handle_input_event(event),
                WorkerMessage::ListenerError(error) => {
                    self.status = format!("No se pudo iniciar la captura global: {error}");
                    self.recording = false;
                }
                WorkerMessage::PlaybackFinished(result) => {
                    self.playing = false;
                    self.playback_stop = None;
                    self.status = match result {
                        Ok(()) => "Reproducción detenida".into(),
                        Err(error) => format!("Error al reproducir: {error}"),
                    };
                }
            }
        }
    }

    fn handle_input_event(&mut self, event: Event) {
        if let EventType::KeyRelease(key) = &event.event_type {
            if self.pressed_hotkeys.remove(&format!("{key:?}")) {
                return;
            }
        }
        if let EventType::KeyPress(key) = &event.event_type {
            if is_control_hotkey(&event.event_type, &self.settings)
                && !self.pressed_hotkeys.insert(format!("{key:?}"))
            {
                return;
            }
            if is_hotkey(key, &self.settings.record_hotkey) {
                if !self.playing {
                    self.toggle_recording();
                }
                return;
            }
            if is_hotkey(key, &self.settings.play_hotkey) {
                if !self.recording {
                    self.request_playback();
                }
                return;
            }
            if is_hotkey(key, &self.settings.stop_hotkey) {
                self.stop_now();
                return;
            }
        }

        if is_control_hotkey(&event.event_type, &self.settings) {
            return;
        }
        if !self.recording {
            return;
        }
        match &event.event_type {
            EventType::KeyPress(_) | EventType::KeyRelease(_) => {
                if self.app_focused || !self.settings.record_keyboard {
                    return;
                }
            }
            EventType::ButtonPress(button) => {
                if self.app_focused {
                    self.ignored_mouse_buttons.insert(*button);
                    return;
                }
                if !self.settings.record_mouse || event_to_action(&event.event_type).is_none() {
                    return;
                }
                self.recorded_mouse_buttons.insert(*button);
            }
            EventType::ButtonRelease(button) => {
                if self.ignored_mouse_buttons.remove(button) {
                    return;
                }
                let completes_recorded_press = self.recorded_mouse_buttons.remove(button);
                if (self.app_focused && !completes_recorded_press)
                    || (!self.settings.record_mouse && !completes_recorded_press)
                {
                    return;
                }
            }
            EventType::MouseMove { .. } => {
                if self.app_focused
                    || !self.settings.record_mouse
                    || !self.settings.record_mouse_moves
                {
                    return;
                }
            }
            EventType::Wheel { .. } => {
                if self.app_focused || !self.settings.record_mouse {
                    return;
                }
            }
        }
        self.append_recorded_event(&event);
    }

    fn append_recorded_event(&mut self, event: &Event) {
        let Some(action) = event_to_action(&event.event_type) else {
            return;
        };
        if self.document.steps.len() >= MAX_STEPS {
            self.stop_recording();
            self.status = format!("Grabación detenida: límite de {MAX_STEPS} eventos alcanzado");
            return;
        }
        let delay_ms = event_delay(self.last_recorded_at, event.time);
        self.document.steps.push(MacroStep { delay_ms, action });
        self.last_recorded_at = Some(event.time);
    }

    fn toggle_recording(&mut self) {
        if self.recording {
            self.stop_recording();
        } else if self.playing {
            self.status = "Detén la reproducción antes de grabar".into();
        } else {
            self.document.steps.clear();
            self.last_recorded_at = None;
            self.ignored_mouse_buttons.clear();
            self.recorded_mouse_buttons.clear();
            self.recording = true;
            self.status = "Grabando… usa F8 o Detener para finalizar".into();
        }
    }

    fn stop_recording(&mut self) {
        self.recording = false;
        self.last_recorded_at = None;
        self.status = format!(
            "Grabación finalizada · {} eventos",
            self.document.steps.len()
        );
    }

    fn stop_now(&mut self) {
        if self.recording {
            self.stop_recording();
        }
        if let Some(stop) = &self.playback_stop {
            stop.store(true, Ordering::SeqCst);
        } else if !self.recording {
            self.status = "Listo".into();
        }
    }

    fn request_playback(&mut self) {
        if self.recording {
            self.status = "Detén la grabación antes de reproducir".into();
            return;
        }
        let Some(repeat_count) = self.repeat_count_value() else {
            self.status = "Indica un número de repeticiones válido".into();
            return;
        };
        if self.document.steps.is_empty() {
            self.status = "La macro no contiene eventos".into();
            return;
        }
        if repeat_count == 0 {
            self.confirm_infinite_playback = true;
        } else {
            self.start_playback(repeat_count);
        }
    }

    fn start_playback(&mut self, repeat_count: usize) {
        if self.playing || self.document.steps.is_empty() {
            return;
        }
        let events = match self
            .document
            .steps
            .iter()
            .map(|step| action_to_event(&step.action).map(|event| (step.delay_ms, event)))
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(events) => events,
            Err(error) => {
                self.status = format!("Macro no compatible: {error}");
                return;
            }
        };

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let sender = self.sender.clone();
        self.playing = true;
        self.playback_stop = Some(stop);
        self.status = if repeat_count == 0 {
            "Reproduciendo · repetición infinita (F10 para detener)".into()
        } else {
            format!("Reproduciendo · {repeat_count} repetición(es)")
        };

        let result = thread::Builder::new()
            .name("macro-playback".into())
            .spawn(move || {
                let result = playback_loop(&events, repeat_count, &thread_stop);
                let _ = sender.send(WorkerMessage::PlaybackFinished(result));
            });
        if let Err(error) = result {
            self.playing = false;
            self.playback_stop = None;
            self.status = format!("No se pudo iniciar la reproducción: {error}");
        }
    }

    fn repeat_count_value(&self) -> Option<usize> {
        self.repeat_count.trim().parse().ok()
    }

    fn save_macro(&mut self) {
        self.document.name = self.document.name.trim().to_owned();
        if let Err(error) = self.document.validate() {
            self.status = error;
            return;
        }
        let file_name = format!("{}.rmacro.json", safe_file_name(&self.document.name));
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Macro JSON", &["json"])
            .set_file_name(&file_name)
            .save_file()
        else {
            return;
        };
        match serde_json::to_vec_pretty(&self.document)
            .map_err(|error| error.to_string())
            .and_then(|bytes| fs::write(path, bytes).map_err(|error| error.to_string()))
        {
            Ok(()) => self.status = "Macro guardada correctamente".into(),
            Err(error) => self.status = format!("No se pudo guardar la macro: {error}"),
        }
    }

    fn load_macro(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Macro JSON", &["json"])
            .pick_file()
        else {
            return;
        };
        match read_macro(path) {
            Ok(document) => {
                self.document = document;
                self.status = format!(
                    "Macro «{}» cargada · {} eventos",
                    self.document.name,
                    self.document.steps.len()
                );
            }
            Err(error) => self.status = format!("No se pudo abrir la macro: {error}"),
        }
    }

    fn draw_header(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("●")
                    .color(egui::Color32::from_rgb(88, 166, 255))
                    .size(22.0),
            );
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Macro Recorder")
                        .size(21.0)
                        .strong()
                        .color(egui::Color32::from_rgb(240, 246, 252)),
                );
                ui.label(
                    egui::RichText::new("Automatización simple, bajo tu control")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(139, 148, 158)),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let color = if self.recording {
                    egui::Color32::from_rgb(248, 81, 73)
                } else if self.playing {
                    egui::Color32::from_rgb(63, 185, 80)
                } else {
                    egui::Color32::from_rgb(139, 148, 158)
                };
                let label = if self.recording {
                    "● GRABANDO"
                } else if self.playing {
                    "▶ REPRODUCIENDO"
                } else {
                    "● EN ESPERA"
                };
                ui.label(egui::RichText::new(label).color(color).strong().size(11.0));
            });
        });
    }

    fn draw_controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("Controles");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let record_label = if self.recording {
                "■  Finalizar"
            } else {
                "●  Grabar"
            };
            let record = ui.add_sized(
                [125.0, 42.0],
                egui::Button::new(egui::RichText::new(record_label).strong()).fill(
                    if self.recording {
                        egui::Color32::from_rgb(218, 72, 63)
                    } else {
                        egui::Color32::from_rgb(35, 134, 54)
                    },
                ),
            );
            if record.clicked() {
                self.toggle_recording();
            }

            let play = ui.add_enabled(
                !self.recording && !self.document.steps.is_empty(),
                egui::Button::new("▶  Reproducir")
                    .fill(egui::Color32::from_rgb(31, 111, 235))
                    .min_size([130.0, 42.0].into()),
            );
            if play.clicked() {
                self.request_playback();
            }

            let stop = ui.add_sized(
                [110.0, 42.0],
                egui::Button::new("■  Detener").fill(egui::Color32::from_rgb(48, 54, 61)),
            );
            if stop.clicked() {
                self.stop_now();
            }
        });
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!(
                "{} eventos · límite {}",
                self.document.steps.len(),
                MAX_STEPS
            ))
            .color(egui::Color32::from_rgb(139, 148, 158)),
        );
    }

    fn draw_macro_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Macro");
        ui.add_space(8.0);
        ui.label("Nombre");
        ui.text_edit_singleline(&mut self.document.name);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label("Repetir");
            ui.add(
                egui::TextEdit::singleline(&mut self.repeat_count)
                    .desired_width(72.0)
                    .hint_text("1"),
            );
            ui.label("veces");
        });
        ui.label(
            egui::RichText::new("Escribe 0 para repetir hasta detener.")
                .size(11.0)
                .color(egui::Color32::from_rgb(139, 148, 158)),
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("Guardar…").clicked() {
                self.save_macro();
            }
            if ui.button("Abrir…").clicked() && !self.recording && !self.playing {
                self.load_macro();
            }
        });
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("La reproducción controla el teclado y el ratón globalmente.")
                .size(11.0)
                .color(egui::Color32::from_rgb(230, 170, 70)),
        );
    }

    fn draw_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.heading("Ajustes");
        ui.add_space(8.0);
        ui.label("Atajos globales");
        changed |= hotkey_combo(
            ui,
            "Grabar / finalizar",
            &mut self.settings.record_hotkey,
            &[
                self.settings.play_hotkey.as_str(),
                self.settings.stop_hotkey.as_str(),
            ],
        );
        changed |= hotkey_combo(
            ui,
            "Reproducir",
            &mut self.settings.play_hotkey,
            &[
                self.settings.record_hotkey.as_str(),
                self.settings.stop_hotkey.as_str(),
            ],
        );
        changed |= hotkey_combo(
            ui,
            "Detener inmediatamente",
            &mut self.settings.stop_hotkey,
            &[
                self.settings.record_hotkey.as_str(),
                self.settings.play_hotkey.as_str(),
            ],
        );
        ui.add_space(12.0);
        ui.label("Capturar");
        changed |= ui
            .checkbox(&mut self.settings.record_keyboard, "Teclado")
            .changed();
        changed |= ui
            .checkbox(&mut self.settings.record_mouse, "Clics y rueda del ratón")
            .changed();
        changed |= ui
            .checkbox(
                &mut self.settings.record_mouse_moves,
                "Movimiento del ratón",
            )
            .changed();
        changed
    }

    fn draw_event_log(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Registro de eventos");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new("Los tiempos se conservan al reproducir")
                        .size(11.0)
                        .color(egui::Color32::from_rgb(139, 148, 158)),
                );
            });
        });
        ui.add_space(8.0);

        egui::Grid::new("event-log-header")
            .num_columns(3)
            .min_col_width(30.0)
            .show(ui, |ui| {
                ui.strong("#");
                ui.strong("Evento");
                ui.strong("Espera");
                ui.end_row();
            });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("event-log")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let first_visible = self.document.steps.len().saturating_sub(500);
                for (index, step) in self.document.steps.iter().enumerate().skip(first_visible) {
                    egui::Grid::new(("event-row", index))
                        .num_columns(3)
                        .min_col_width(30.0)
                        .show(ui, |ui| {
                            ui.label(format!("{:04}", index + 1));
                            ui.label(action_description(&step.action));
                            ui.label(format!("{} ms", step.delay_ms));
                            ui.end_row();
                        });
                    ui.separator();
                }
                if self.document.steps.is_empty() {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new("Tu macro aparecerá aquí")
                                .color(egui::Color32::from_rgb(139, 148, 158)),
                        );
                        ui.label(
                            egui::RichText::new("Pulsa Grabar y realiza una acción para empezar.")
                                .size(11.0)
                                .color(egui::Color32::from_rgb(110, 118, 129)),
                        );
                    });
                }
            });
    }

    fn draw_infinite_confirmation(&mut self, ctx: &egui::Context) {
        if !self.confirm_infinite_playback {
            return;
        }
        let mut open = self.confirm_infinite_playback;
        let mut cancel = false;
        let mut start = false;
        egui::Window::new("Repetición infinita")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(330.0);
                ui.label("La macro se repetirá sin límite y controlará el teclado y el ratón.");
                ui.label("Deténla con F10 o con el botón Detener.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Cancelar").clicked() {
                        cancel = true;
                    }
                    if ui
                        .button(
                            egui::RichText::new("Iniciar repetición")
                                .strong()
                                .color(egui::Color32::from_rgb(248, 81, 73)),
                        )
                        .clicked()
                    {
                        start = true;
                    }
                });
            });
        self.confirm_infinite_playback = open && !cancel && !start;
        if start {
            self.start_playback(0);
        }
    }
}

impl eframe::App for MacroRecorderApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.app_focused = ctx.input(|input| input.focused);
        self.handle_worker_messages();
        ctx.set_visuals(egui::Visuals::dark());
        ctx.request_repaint_after(std::time::Duration::from_millis(10));

        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(22, 27, 34))
                    .inner_margin(16),
            )
            .show(ctx, |ui| self.draw_header(ui));

        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(22, 27, 34))
                    .inner_margin(10),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("●").color(egui::Color32::from_rgb(63, 185, 80)));
                    ui.label(&self.status);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!(
                            "{}  ·  {}  ·  {}",
                            self.settings.record_hotkey,
                            self.settings.play_hotkey,
                            self.settings.stop_hotkey
                        ));
                    });
                });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.0);
            self.draw_controls(ui);
            ui.add_space(16.0);
            ui.columns(2, |columns| {
                columns[0].group(|ui| {
                    ui.set_min_height(130.0);
                    self.draw_macro_panel(ui);
                });
                columns[1].group(|ui| {
                    ui.set_min_height(130.0);
                    if self.draw_settings(ui) {
                        match save_settings(&self.settings) {
                            Ok(()) => self.status = "Ajustes guardados".into(),
                            Err(error) => {
                                self.status = format!("No se pudieron guardar los ajustes: {error}")
                            }
                        }
                    }
                });
            });
            ui.add_space(16.0);
            egui::Frame::group(ui.style())
                .fill(egui::Color32::from_rgb(22, 27, 34))
                .show(ui, |ui| {
                    ui.set_min_height(260.0);
                    self.draw_event_log(ui);
                });
        });

        self.draw_infinite_confirmation(ctx);
    }
}

impl Drop for MacroRecorderApp {
    fn drop(&mut self) {
        if let Some(stop) = &self.playback_stop {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

fn playback_loop(
    events: &[(u64, EventType)],
    repeat_count: usize,
    stop: &AtomicBool,
) -> Result<(), String> {
    let mut iteration = 0usize;
    while repeat_count == 0 || iteration < repeat_count {
        for (index, (delay_ms, event)) in events.iter().enumerate() {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            if index > 0 && wait_interruptibly(*delay_ms, stop) {
                return Ok(());
            }
            rdev::simulate(event).map_err(|error| format!("{error:?}"))?;
        }
        iteration = iteration.saturating_add(1);
    }
    Ok(())
}

fn wait_interruptibly(delay_ms: u64, stop: &AtomicBool) -> bool {
    let mut remaining = delay_ms;
    while remaining > 0 {
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        let slice = remaining.min(5);
        thread::sleep(std::time::Duration::from_millis(slice));
        remaining -= slice;
    }
    stop.load(Ordering::SeqCst)
}

fn is_control_hotkey(event: &EventType, settings: &Settings) -> bool {
    let key = match event {
        EventType::KeyPress(key) | EventType::KeyRelease(key) => key,
        _ => return false,
    };
    [
        settings.record_hotkey.as_str(),
        settings.play_hotkey.as_str(),
        settings.stop_hotkey.as_str(),
    ]
    .iter()
    .any(|hotkey| is_hotkey(key, hotkey))
}

fn hotkey_combo(ui: &mut egui::Ui, label: &str, selected: &mut String, reserved: &[&str]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(label)
            .selected_text(selected.as_str())
            .show_ui(ui, |ui| {
                for hotkey in HOTKEYS {
                    if reserved.contains(&hotkey) && selected != hotkey {
                        continue;
                    }
                    changed |= ui
                        .selectable_value(selected, hotkey.to_owned(), hotkey)
                        .changed();
                }
            });
    });
    changed
}

fn action_description(action: &MacroAction) -> String {
    match action {
        MacroAction::KeyPress { key } => format!("Tecla pulsada · {key}"),
        MacroAction::KeyRelease { key } => format!("Tecla liberada · {key}"),
        MacroAction::ButtonPress { button } => format!("Clic pulsado · {button}"),
        MacroAction::ButtonRelease { button } => format!("Clic liberado · {button}"),
        MacroAction::MouseMove { x, y } => format!("Movimiento · {:.0}, {:.0}", x, y),
        MacroAction::Wheel { delta_x, delta_y } => {
            format!("Rueda · {delta_x}, {delta_y}")
        }
    }
}

fn safe_file_name(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                '_'
            } else {
                character
            }
        })
        .collect();
    let trimmed = sanitized.trim().trim_matches('.');
    if trimmed.is_empty() {
        "macro".into()
    } else {
        trimmed.to_owned()
    }
}

fn settings_path() -> Option<PathBuf> {
    dirs::config_dir().map(|path| path.join("RustMacroRecorder").join("settings.json"))
}

fn load_settings() -> Result<Settings, String> {
    let Some(path) = settings_path() else {
        return Ok(Settings::default());
    };
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Settings::default())
        }
        Err(error) => return Err(error.to_string()),
    };
    let settings: Settings =
        serde_json::from_slice(&bytes).map_err(|error| format!("JSON no válido: {error}"))?;
    if !valid_settings(&settings) {
        return Err("los atajos globales deben ser distintos y compatibles".into());
    }
    Ok(settings)
}

fn valid_settings(settings: &Settings) -> bool {
    HOTKEYS.contains(&settings.record_hotkey.as_str())
        && HOTKEYS.contains(&settings.play_hotkey.as_str())
        && HOTKEYS.contains(&settings.stop_hotkey.as_str())
        && settings.record_hotkey != settings.play_hotkey
        && settings.record_hotkey != settings.stop_hotkey
        && settings.play_hotkey != settings.stop_hotkey
}

fn save_settings(settings: &Settings) -> Result<(), String> {
    if !valid_settings(settings) {
        return Err("Los atajos deben ser distintos.".into());
    }
    let path = settings_path().ok_or("No se encontró la carpeta de configuración")?;
    let parent = path.parent().ok_or("Ruta de configuración no válida")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| error.to_string())
}

fn read_macro(path: PathBuf) -> Result<MacroDocument, String> {
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_MACRO_BYTES {
        return Err("El archivo supera el límite de 20 MiB.".into());
    }
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let document: MacroDocument =
        serde_json::from_reader(BufReader::new(file)).map_err(|error| error.to_string())?;
    document.validate()?;
    Ok(document)
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 760.0])
            .with_min_inner_size([760.0, 620.0])
            .with_title("Rust Macro Recorder"),
        ..Default::default()
    };
    eframe::run_native(
        "Rust Macro Recorder",
        options,
        Box::new(|_creation_context| Ok(Box::<MacroRecorderApp>::default())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_file_name_removes_windows_path_characters() {
        assert_eq!(safe_file_name(r"..\bad:name?.json"), "_bad_name_.json");
        assert_eq!(safe_file_name("..."), "macro");
    }

    #[test]
    fn hotkey_settings_must_be_distinct_and_supported() {
        let defaults = Settings::default();
        assert!(valid_settings(&defaults));

        let mut duplicate = defaults.clone();
        duplicate.stop_hotkey = duplicate.play_hotkey.clone();
        assert!(!valid_settings(&duplicate));

        let mut unsupported = defaults;
        unsupported.play_hotkey = "Escape".into();
        assert!(!valid_settings(&unsupported));
    }

    #[test]
    fn a_requested_stop_interrupts_playback_waits() {
        let stop = AtomicBool::new(true);
        assert!(wait_interruptibly(100, &stop));
    }
}
