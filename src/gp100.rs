use anyhow::{ensure, Result};
use serde::Deserialize;

const HEADER: [u8; 9] = [0xF0, 0x21, 0x25, 0x7F, 0x47, 0x50, 0x2D, 0x64, 0x12];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchBank {
    Factory,
    User,
}

impl PatchBank {
    pub fn protocol_byte(self) -> u8 {
        match self {
            Self::Factory => 0x01,
            Self::User => 0x00,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Factory => "F",
            Self::User => "P",
        }
    }
}

pub fn nibbles(value: u32, byte_count: usize) -> Vec<u8> {
    let mut result = Vec::with_capacity(byte_count * 2);
    for byte_index in 0..byte_count {
        let byte = ((value >> (byte_index * 8)) & 0xFF) as u8;
        result.extend([byte >> 4, byte & 0x0F]);
    }
    result
}

fn sysex(data: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(HEADER.len() + data.len() + 1);
    message.extend(HEADER);
    message.extend(data);
    message.push(0xF7);
    message
}

pub fn patch_message(bank: PatchBank, patch_index: usize) -> Result<Vec<u8>> {
    ensure!(
        patch_index < 99,
        "patch index must be between 0 and 98"
    );
    let mut data = vec![0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
    data[5] = bank.protocol_byte();
    data.extend(nibbles(patch_index as u32, 1));
    data.extend([0x00, 0x00]);
    Ok(sysex(&data))
}

pub fn parse_patch_message(message: &[u8]) -> Option<(PatchBank, usize)> {
    if message.len() < 20 || message.first() != Some(&0xF0) || message.last() != Some(&0xF7) {
        return None;
    }
    if message.get(..HEADER.len()) != Some(HEADER.as_slice()) {
        return None;
    }

    let bank = match message.get(14).copied()? {
        0x00 => PatchBank::User,
        0x01 => PatchBank::Factory,
        _ => return None,
    };
    let high = *message.get(17)?;
    let low = *message.get(18)?;
    if high > 0x0F || low > 0x0F {
        return None;
    }
    let patch_index = usize::from((high << 4) | low);
    (patch_index < 99).then_some((bank, patch_index))
}

pub fn block_enabled_message(block_id: u8, enabled: bool) -> Vec<u8> {
    let mut data = vec![0x10, block_id, 0x00, 0x00];
    data.extend(nibbles(u32::from(enabled), 2));
    sysex(&data)
}

pub fn effect_type_messages(block_id: u8, type_code: u32) -> Vec<Vec<u8>> {
    let mut data = vec![0x10, block_id, 0x00, 0x01];
    data.extend(nibbles(type_code, 4));
    vec![sysex(&data), block_enabled_message(block_id, true)]
}

pub fn parameter_message(
    block_id: u8,
    type_code: u32,
    parameter_index: usize,
    value: f32,
) -> Result<Vec<u8>> {
    ensure!(value.is_finite(), "parameter value must be finite");
    ensure!(
        parameter_index <= u32::MAX as usize,
        "parameter index is too large"
    );

    let bits = u32::from_be_bytes(value.to_be_bytes());
    let top_16_bits = bits >> 16;
    let mut data = vec![0x10, block_id, 0x00, 0x02];
    data.extend(nibbles(type_code, 4));
    data.extend(nibbles(parameter_index as u32, 4));
    data.extend(nibbles(top_16_bits, 2));
    Ok(sysex(&data))
}

#[derive(Debug, Deserialize)]
pub struct Gp100Catalog {
    pub blocks: Vec<EffectBlock>,
}

#[derive(Debug, Deserialize)]
pub struct EffectBlock {
    pub name: String,
    pub id: u8,
    pub color: String,
    pub default_params: Vec<String>,
    pub types: Vec<EffectType>,
}

#[derive(Debug, Deserialize)]
pub struct EffectType {
    pub name: String,
    pub code: u32,
    pub has_custom_controls: bool,
    pub controls: Vec<EffectControl>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ControlKind {
    Knob,
    Switch,
    Combo,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EffectControl {
    pub name: String,
    pub kind: ControlKind,
    #[serde(rename = "min")]
    pub min_value: f32,
    #[serde(rename = "max")]
    pub max_value: f32,
    pub default: f32,
    pub step: f32,
    pub options: Vec<ControlOption>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ControlOption {
    pub label: String,
    pub value: f32,
}

impl Gp100Catalog {
    pub fn from_json(json: &str) -> Result<Self> {
        let catalog: Self = serde_json::from_str(json)?;
        ensure!(!catalog.blocks.is_empty(), "effect catalog contains no blocks");
        for block in &catalog.blocks {
            ensure!(!block.types.is_empty(), "block {} has no effect types", block.name);
            for effect in &block.types {
                for control in &effect.controls {
                    if control.kind != ControlKind::Knob {
                        ensure!(
                            !control.options.is_empty(),
                            "control {} in {} has no options",
                            control.name,
                            effect.name
                        );
                    }
                }
            }
        }
        Ok(catalog)
    }

    pub fn controls_for(
        &self,
        block: &EffectBlock,
        effect: &EffectType,
    ) -> Vec<EffectControl> {
        if effect.has_custom_controls {
            return effect.controls.clone();
        }

        block
            .default_params
            .iter()
            .map(|name| EffectControl {
                name: name.clone(),
                kind: ControlKind::Knob,
                min_value: 0.0,
                max_value: 99.0,
                default: 50.0,
                step: 1.0,
                options: Vec::new(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_values_as_low_byte_first_nibbles() {
        assert_eq!(nibbles(0x1234, 2), [0x03, 0x04, 0x01, 0x02]);
    }

    #[test]
    fn encodes_known_patch_and_effect_messages() {
        assert_eq!(
            patch_message(PatchBank::User, 0).unwrap(),
            [
                HEADER.as_slice(),
                &[0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF7]
            ]
            .concat()
        );
        assert_eq!(
            patch_message(PatchBank::Factory, 98).unwrap(),
            [
                HEADER.as_slice(),
                &[
                    0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x06, 0x02, 0x00, 0x00,
                    0xF7
                ]
            ]
            .concat()
        );
        assert_eq!(
            block_enabled_message(0x02, true),
            [
                HEADER.as_slice(),
                &[0x10, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0xF7]
            ]
            .concat()
        );
        let messages = effect_type_messages(0x02, 0x03000000);
        assert_eq!(messages.len(), 2);
        assert_eq!(
            &messages[0][HEADER.len()..messages[0].len() - 1],
            &[
                0x10, 0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03
            ]
        );
    }

    #[test]
    fn encodes_float_parameter_value_like_python_prototype() {
        let message = parameter_message(0x02, 0, 0, 99.0).unwrap();
        assert_eq!(
            &message[HEADER.len()..message.len() - 1],
            &[
                0x10, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x06, 0x04, 0x02
            ]
        );
        assert!(parameter_message(0x02, 0, 0, f32::NAN).is_err());
    }

    #[test]
    fn loads_catalog_and_effect_controls() {
        let catalog = Gp100Catalog::from_json(include_str!("gp100_catalog.json")).unwrap();
        assert_eq!(catalog.blocks.len(), 9);
        assert_eq!(catalog.blocks.iter().map(|block| block.types.len()).sum::<usize>(), 165);

        let block = catalog.blocks.iter().find(|block| block.name == "DST").unwrap();
        let effect = block.types.iter().find(|effect| effect.name == "Penesas").unwrap();
        let controls = catalog.controls_for(block, effect);
        assert_eq!(controls[0].name, "Gain");
        assert_eq!(controls[0].default, 50.0);
    }

    #[test]
    fn rejects_patch_numbers_outside_sysex_range() {
        assert!(patch_message(PatchBank::User, 99).is_err());
    }

    #[test]
    fn parses_user_and_factory_patch_rx_messages() {
        let user = patch_message(PatchBank::User, 98).unwrap();
        assert_eq!(parse_patch_message(&user), Some((PatchBank::User, 98)));
        let factory = patch_message(PatchBank::Factory, 0).unwrap();
        assert_eq!(parse_patch_message(&factory), Some((PatchBank::Factory, 0)));
    }

    #[test]
    fn parses_captured_patch_boundaries() {
        let p99 = [
            0xF0, 0x21, 0x25, 0x7F, 0x47, 0x50, 0x2D, 0x64, 0x12, 0x00, 0x02, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x06, 0x02, 0x00, 0x00, 0xF7,
        ];
        assert_eq!(parse_patch_message(&p99), Some((PatchBank::User, 98)));

        let f01 = [
            0xF0, 0x21, 0x25, 0x7F, 0x47, 0x50, 0x2D, 0x64, 0x12, 0x00, 0x02, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF7,
        ];
        assert_eq!(parse_patch_message(&f01), Some((PatchBank::Factory, 0)));

        let f99 = [
            0xF0, 0x21, 0x25, 0x7F, 0x47, 0x50, 0x2D, 0x64, 0x12, 0x00, 0x02, 0x00, 0x00,
            0x00, 0x01, 0x00, 0x00, 0x06, 0x02, 0x00, 0x00, 0xF7,
        ];
        assert_eq!(parse_patch_message(&f99), Some((PatchBank::Factory, 98)));

        let p01 = [
            0xF0, 0x21, 0x25, 0x7F, 0x47, 0x50, 0x2D, 0x64, 0x12, 0x00, 0x02, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xF7,
        ];
        assert_eq!(parse_patch_message(&p01), Some((PatchBank::User, 0)));
    }
}
