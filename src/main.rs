mod gp100;
mod midi;

use eframe::{egui, App, Frame, NativeOptions};
use egui::{Color32, RichText, Stroke};
use gp100::{ControlKind, EffectBlock, EffectControl, Gp100Catalog, PatchBank};
use midi::{MidiDevice, MidiSession};
use std::collections::VecDeque;
use std::time::Duration;

const CATALOG_JSON: &str = include_str!("gp100_catalog.json");
const PATCH_COUNT: usize = 99;
const MAX_LOG_ENTRIES: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PatchSelection {
    bank: PatchBank,
    index: usize,
}

struct BlockState {
    enabled: bool,
    type_index: usize,
    values: Vec<f32>,
}

impl BlockState {
    fn new(catalog: &Gp100Catalog, block: &EffectBlock) -> Self {
        let values = block
            .types
            .first()
            .map(|effect| {
                catalog
                    .controls_for(block, effect)
                    .iter()
                    .map(|control| control.default)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            enabled: false,
            type_index: 0,
            values,
        }
    }
}

enum EditorCommand {
    Patch(PatchSelection),
    BlockEnabled {
        block_id: u8,
        enabled: bool,
    },
    EffectType {
        block_id: u8,
        type_code: u32,
    },
    Parameter {
        block_id: u8,
        type_code: u32,
        parameter_index: usize,
        value: f32,
    },
}

struct Gp100App {
    catalog: Option<Gp100Catalog>,
    startup_error: Option<String>,
    block_states: Vec<BlockState>,
    midi_devices: Vec<MidiDevice>,
    selected_device: Option<usize>,
    session: Option<MidiSession>,
    selected_patch: PatchSelection,
    log: VecDeque<String>,
}

impl Gp100App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let (catalog, startup_error) = match Gp100Catalog::from_json(CATALOG_JSON) {
            Ok(catalog) => (Some(catalog), None),
            Err(error) => (None, Some(format!("Failed to load effect catalog: {error:#}"))),
        };
        let block_states = catalog
            .as_ref()
            .map(|catalog| {
                catalog
                    .blocks
                    .iter()
                    .map(|block| BlockState::new(catalog, block))
                    .collect()
            })
            .unwrap_or_default();

        let mut app = Self {
            catalog,
            startup_error,
            block_states,
            midi_devices: Vec::new(),
            selected_device: None,
            session: None,
            selected_patch: PatchSelection {
                bank: PatchBank::User,
                index: 0,
            },
            log: VecDeque::new(),
        };
        if let Some(error) = app.startup_error.clone() {
            app.push_log(error);
        }
        app.refresh_devices();
        app
    }

    fn push_log(&mut self, message: impl Into<String>) {
        if self.log.len() == MAX_LOG_ENTRIES {
            self.log.pop_front();
        }
        self.log.push_back(message.into());
    }

    fn refresh_devices(&mut self) {
        let selected_name = self
            .selected_device
            .and_then(|index| self.midi_devices.get(index))
            .map(|device| device.name.clone());
        match midi::list_midi_devices() {
            Ok(devices) => {
                self.selected_device = selected_name
                    .as_ref()
                    .and_then(|name| devices.iter().position(|device| &device.name == name))
                    .or_else(|| (!devices.is_empty()).then_some(0));
                self.midi_devices = devices;
                self.push_log(format!("Found {} paired MIDI device(s)", self.midi_devices.len()));
            }
            Err(error) => {
                self.midi_devices.clear();
                self.selected_device = None;
                self.push_log(format!("Failed to list MIDI devices: {error:#}"));
            }
        }
    }

    fn toggle_connection(&mut self) {
        if self.session.is_some() {
            self.session = None;
            self.push_log("Disconnected from MIDI device");
            return;
        }
        let Some(device) = self
            .selected_device
            .and_then(|index| self.midi_devices.get(index))
            .cloned()
        else {
            self.push_log("No paired MIDI device selected");
            return;
        };
        match midi::connect(&device) {
            Ok(session) => {
                self.push_log(format!("Connected to {}", device.name));
                self.session = Some(session);
            }
            Err(error) => self.push_log(format!("Failed to connect: {error:#}")),
        }
    }

    fn send_command(&mut self, command: EditorCommand) {
        let description = match &command {
            EditorCommand::Patch(patch) => format!(
                "Patch -> {}{:02}",
                patch.bank.label(),
                patch.index + 1
            ),
            EditorCommand::BlockEnabled { block_id, enabled } => {
                format!("Block {block_id} -> {}", if *enabled { "ON" } else { "OFF" })
            }
            EditorCommand::EffectType {
                block_id,
                type_code,
            } => format!("Block {block_id} type -> 0x{type_code:08X}"),
            EditorCommand::Parameter {
                block_id,
                parameter_index,
                value,
                ..
            } => format!("Block {block_id} param[{parameter_index}] -> {value:.2}"),
        };

        let result = if let Some(session) = self.session.as_mut() {
            let messages = match command {
                EditorCommand::Patch(patch) => gp100::patch_message(patch.bank, patch.index)
                    .map(|message| vec![message]),
                EditorCommand::BlockEnabled { block_id, enabled } => {
                    Ok(vec![gp100::block_enabled_message(block_id, enabled)])
                }
                EditorCommand::EffectType {
                    block_id,
                    type_code,
                } => Ok(gp100::effect_type_messages(block_id, type_code)),
                EditorCommand::Parameter {
                    block_id,
                    type_code,
                    parameter_index,
                    value,
                } => gp100::parameter_message(block_id, type_code, parameter_index, value)
                    .map(|message| vec![message]),
            };
            messages.and_then(|messages| {
                for message in messages {
                    session.send(&message)?;
                }
                Ok(())
            })
        } else {
            Ok(())
        };

        match result {
            Ok(()) => self.push_log(description),
            Err(error) => self.push_log(format!("{description} (send failed: {error:#})")),
        }
    }

    fn poll_midi(&mut self) {
        let messages: Vec<Vec<u8>> = self
            .session
            .as_ref()
            .map(|session| session.received_messages.try_iter().collect())
            .unwrap_or_default();
        for message in messages {
            if let Some((bank, index)) = gp100::parse_patch_message(&message) {
                self.selected_patch = PatchSelection { bank, index };
            }
            self.push_log(format!("RX {message:?}"));
        }
    }

    fn draw_header(&mut self, ctx: &egui::Context) -> (bool, bool) {
        let mut refresh = false;
        let mut toggle_connection = false;
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new("VALETON GP-100").color(Color32::from_rgb(255, 107, 107)));
                ui.separator();
                ui.label("MIDI");
                let selected_name = self
                    .selected_device
                    .and_then(|index| self.midi_devices.get(index))
                    .map(|device| device.name.as_str())
                    .unwrap_or("No paired device");
                egui::ComboBox::from_id_source("midi_device")
                    .selected_text(selected_name)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for (index, device) in self.midi_devices.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.selected_device,
                                Some(index),
                                &device.name,
                            );
                        }
                    });
                if ui.button("Refresh").clicked() {
                    refresh = true;
                }
                let button_text = if self.session.is_some() {
                    "Disconnect"
                } else {
                    "Connect"
                };
                if ui.button(button_text).clicked() {
                    toggle_connection = true;
                }
                let status_color = if self.session.is_some() {
                    Color32::from_rgb(61, 221, 153)
                } else {
                    Color32::GRAY
                };
                ui.colored_label(
                    status_color,
                    if self.session.is_some() { "CONNECTED" } else { "OFFLINE" },
                );
            });
        });
        (refresh, toggle_connection)
    }

    fn draw_patches(&mut self, ctx: &egui::Context) -> Vec<EditorCommand> {
        let mut commands = Vec::new();
        egui::TopBottomPanel::top("patches").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("PATCH").strong());
                let mut bank = self.selected_patch.bank;
                if ui
                    .selectable_label(bank == PatchBank::Factory, "FACTORY")
                    .clicked()
                {
                    bank = PatchBank::Factory;
                    if self.selected_patch.bank != bank {
                        self.selected_patch.bank = bank;
                        commands.push(EditorCommand::Patch(PatchSelection {
                            bank,
                            index: self.selected_patch.index,
                        }));
                    }
                }
                if ui
                    .selectable_label(bank == PatchBank::User, "USER")
                    .clicked()
                {
                    bank = PatchBank::User;
                    if self.selected_patch.bank != bank {
                        self.selected_patch.bank = bank;
                        commands.push(EditorCommand::Patch(PatchSelection {
                            bank,
                            index: self.selected_patch.index,
                        }));
                    }
                }

                egui::ScrollArea::horizontal()
                    .max_width(ui.available_width())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for index in 0..PATCH_COUNT {
                                let selected = self.selected_patch.bank == bank
                                    && self.selected_patch.index == index;
                                let label = format!("{}{:02}", bank.label(), index + 1);
                                let response = ui.selectable_label(selected, label);
                                if response.clicked() {
                                    let patch = PatchSelection { bank, index };
                                    self.selected_patch = patch;
                                    commands.push(EditorCommand::Patch(patch));
                                }
                            }
                        });
                    });
            });
        });
        commands
    }

    fn draw_block(
        ui: &mut egui::Ui,
        block_index: usize,
        block: &EffectBlock,
        state: &mut BlockState,
        catalog: &Gp100Catalog,
        commands: &mut Vec<EditorCommand>,
    ) {
        let color = parse_color(&block.color);
        egui::Frame::group(ui.style())
            .fill(Color32::from_rgb(34, 36, 50))
            .stroke(Stroke::new(1.0_f32, color))
            .show(ui, |ui| {
                ui.set_min_width(148.0);
                ui.set_max_width(170.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&block.name).color(color).strong());
                        if ui.checkbox(&mut state.enabled, "On").changed() {
                            commands.push(EditorCommand::BlockEnabled {
                                block_id: block.id,
                                enabled: state.enabled,
                            });
                        }
                    });

                    let old_type_index = state.type_index;
                    let selected_type = block
                        .types
                        .get(state.type_index)
                        .map(|effect| effect.name.as_str())
                        .unwrap_or("Unknown effect");
                    egui::ComboBox::from_id_source(("effect_type", block_index))
                        .selected_text(selected_type)
                        .width(132.0)
                        .show_ui(ui, |ui| {
                            for (type_index, effect) in block.types.iter().enumerate() {
                                ui.selectable_value(
                                    &mut state.type_index,
                                    type_index,
                                    &effect.name,
                                );
                            }
                        });
                    if old_type_index != state.type_index {
                        if let Some(effect) = block.types.get(state.type_index) {
                            let controls = catalog.controls_for(block, effect);
                            state.values = controls.iter().map(|control| control.default).collect();
                            state.enabled = true;
                            commands.push(EditorCommand::EffectType {
                                block_id: block.id,
                                type_code: effect.code,
                            });
                        }
                    }

                    let Some(effect) = block.types.get(state.type_index) else {
                        ui.colored_label(Color32::RED, "No effect type available");
                        return;
                    };
                    let controls = catalog.controls_for(block, effect);
                    if state.values.len() != controls.len() {
                        state.values = controls.iter().map(|control| control.default).collect();
                    }
                    for (parameter_index, control) in controls.iter().enumerate() {
                        draw_control(ui, block, effect.code, parameter_index, control, state, commands);
                    }
                });
            });
    }
}

impl App for Gp100App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut Frame) {
        self.poll_midi();
        let (refresh, toggle_connection) = self.draw_header(ctx);
        if refresh {
            self.refresh_devices();
        }
        if toggle_connection {
            self.toggle_connection();
        }
        let mut commands = self.draw_patches(ctx);

        egui::TopBottomPanel::bottom("activity_log")
            .resizable(true)
            .default_height(150.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("MIDI ACTIVITY").strong());
                    if ui.button("Clear").clicked() {
                        self.log.clear();
                    }
                });
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .max_height(ui.available_height())
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.monospace(line);
                        }
                    });
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(error) = &self.startup_error {
                ui.colored_label(Color32::LIGHT_RED, error);
            } else if let Some(catalog) = &self.catalog {
                ui.label(
                    RichText::new(
                        "Control values are not read from the pedal; displayed values are editor defaults.",
                    )
                    .color(Color32::from_rgb(240, 190, 110)),
                );
                egui::ScrollArea::horizontal()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            for (index, block) in catalog.blocks.iter().enumerate() {
                                Self::draw_block(
                                    ui,
                                    index,
                                    block,
                                    &mut self.block_states[index],
                                    catalog,
                                    &mut commands,
                                );
                                if index + 1 < catalog.blocks.len() {
                                    ui.add_space(2.0);
                                    ui.label(RichText::new("›").size(28.0).weak());
                                }
                            }
                        });
                    });
            }
        });

        for command in commands {
            self.send_command(command);
        }
        if self.session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }
}

fn draw_control(
    ui: &mut egui::Ui,
    block: &EffectBlock,
    type_code: u32,
    parameter_index: usize,
    control: &EffectControl,
    state: &mut BlockState,
    commands: &mut Vec<EditorCommand>,
) {
    let Some(value) = state.values.get_mut(parameter_index) else {
        return;
    };
    let changed = match control.kind {
        ControlKind::Knob => {
            let step = f64::from(control.step.max(0.001));
            ui.add(
                egui::Slider::new(value, control.min_value..=control.max_value)
                    .text(&control.name)
                    .step_by(step),
            )
            .changed()
        }
        ControlKind::Switch | ControlKind::Combo => {
            let selected = control
                .options
                .iter()
                .find(|option| (option.value - *value).abs() < f32::EPSILON)
                .map(|option| option.label.as_str())
                .unwrap_or("Select...");
            let mut changed = false;
            egui::ComboBox::from_id_source(("control", block.id, parameter_index))
                .selected_text(format!("{}: {selected}", control.name))
                .width(132.0)
                .show_ui(ui, |ui| {
                    for option in &control.options {
                        changed |= ui
                            .selectable_value(value, option.value, &option.label)
                            .changed();
                    }
                });
            changed
        }
    };
    if changed {
        commands.push(EditorCommand::Parameter {
            block_id: block.id,
            type_code,
            parameter_index,
            value: *value,
        });
    }
}

fn parse_color(hex: &str) -> Color32 {
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 {
        return Color32::LIGHT_BLUE;
    }
    let Ok(red) = u8::from_str_radix(&hex[0..2], 16) else {
        return Color32::LIGHT_BLUE;
    };
    let Ok(green) = u8::from_str_radix(&hex[2..4], 16) else {
        return Color32::LIGHT_BLUE;
    };
    let Ok(blue) = u8::from_str_radix(&hex[4..6], 16) else {
        return Color32::LIGHT_BLUE;
    };
    Color32::from_rgb(red, green, blue)
}

fn main() -> eframe::Result<()> {
    let options = NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 620.0]),
        ..NativeOptions::default()
    };
    eframe::run_native(
        "Valeton GP-100 Editor",
        options,
        Box::new(|cc| Box::new(Gp100App::new(cc))),
    )
}
