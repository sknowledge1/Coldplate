use coldplate_ipc::i18n::{tr, trf};
use coldplate_proto::octo::Effect;

use super::effect_name;

pub(in crate::controller) fn code_name(code: impl Into<i32>) -> String {
    let code = code.into();
    u8::try_from(code)
        .ok()
        .and_then(Effect::from_code)
        .map_or_else(
            || trf("Effect {0}", &[&code]),
            |e| effect_name(e).to_string(),
        )
}

pub(in crate::controller) fn foreign_note() -> String {
    tr(
        "Coldplate cannot change this controller on this device. Its settings stay as they are. The effect name follows the OCTO's effect codes; what the other settings do here is unverified.",
    )
}
