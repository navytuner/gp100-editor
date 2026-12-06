use anyhow::{anyhow, Context, Result};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::sync::mpsc::{self, Receiver};

#[derive(Clone, Debug)]
pub struct MidiDevice {
    pub name: String,
    input_index: usize,
    output_index: usize,
}

pub struct MidiSession {
    _input: MidiInputConnection<()>,
    output: MidiOutputConnection,
    pub received_messages: Receiver<Vec<u8>>,
}

impl MidiSession {
    pub fn send(&mut self, message: &[u8]) -> Result<()> {
        self.output
            .send(message)
            .context("failed to send MIDI SysEx message")
    }
}

pub fn list_midi_devices() -> Result<Vec<MidiDevice>> {
    let midi_in = MidiInput::new("valeton_gp100_list_in").context("initialize MIDI input")?;
    let midi_out = MidiOutput::new("valeton_gp100_list_out").context("initialize MIDI output")?;
    let input_ports = midi_in.ports();
    let output_ports = midi_out.ports();
    let input_names = input_ports
        .iter()
        .map(|port| midi_in.port_name(port))
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("read MIDI input port names")?;
    let output_names = output_ports
        .iter()
        .map(|port| midi_out.port_name(port))
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("read MIDI output port names")?;

    let mut devices = Vec::new();
    for (output_index, output_name) in output_names.iter().enumerate() {
        let output_client = output_name.split(':').next().unwrap_or(output_name);
        if let Some(input_index) = input_names
            .iter()
            .position(|input_name| input_name.contains(output_client))
        {
            devices.push(MidiDevice {
                name: output_name.clone(),
                input_index,
                output_index,
            });
        }
    }
    Ok(devices)
}

pub fn connect(device: &MidiDevice) -> Result<MidiSession> {
    let midi_out = MidiOutput::new("valeton_gp100_out").context("initialize MIDI output")?;
    let output_port = midi_out
        .ports()
        .into_iter()
        .nth(device.output_index)
        .ok_or_else(|| anyhow!("selected MIDI output is no longer available"))?;
    let output_name = midi_out
        .port_name(&output_port)
        .context("read selected MIDI output name")?;
    if output_name != device.name {
        return Err(anyhow!(
            "MIDI ports changed; refresh the device list before connecting"
        ));
    }
    let output = midi_out
        .connect(&output_port, "valeton_gp100_out")
        .map_err(|error| anyhow!("connect MIDI output: {error}"))?;

    let mut midi_in = MidiInput::new("valeton_gp100_in").context("initialize MIDI input")?;
    midi_in.ignore(Ignore::None);
    let input_port = midi_in
        .ports()
        .into_iter()
        .nth(device.input_index)
        .ok_or_else(|| anyhow!("selected MIDI input is no longer available"))?;
    let input_name = midi_in
        .port_name(&input_port)
        .context("read selected MIDI input name")?;
    let output_client = device.name.split(':').next().unwrap_or(&device.name);
    if !input_name.contains(output_client) {
        return Err(anyhow!(
            "selected MIDI input no longer matches output {}; refresh the device list",
            device.name
        ));
    }
    let (sender, received_messages) = mpsc::channel();
    let input = midi_in
        .connect(
            &input_port,
            "valeton_gp100_in",
            move |_timestamp, message, _| {
                let _ = sender.send(message.to_vec());
            },
            (),
        )
        .map_err(|error| anyhow!("connect MIDI input: {error}"))?;

    Ok(MidiSession {
        _input: input,
        output,
        received_messages,
    })
}
