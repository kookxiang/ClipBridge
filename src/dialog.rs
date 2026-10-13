use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};

use crate::trust::TrustRequest;

const ALLOW_BUTTON: &str = "允许并信任";

fn display_name(value: &str) -> String {
    let name: String = value
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "未知设备".to_string()
    } else {
        name.to_string()
    }
}

fn description(request: &TrustRequest) -> String {
    let mut text = format!(
        "设备：{}\nIP：{}\n设备 ID：{}\n公钥指纹（SHA-256）：\n{}\n\n允许后将保存此设备的信任，并允许它与本机双向同步剪贴板。仅允许你认识的设备。\n\n拒绝后，本次运行期间不会再提示来自此 IP 的未知设备。",
        display_name(&request.device_name), request.ip, request.node_id, request.fingerprint
    );
    if let Some(previous) = &request.previous_fingerprint {
        text = format!("此设备的身份公钥已变更，请确认是否为你重新安装的设备。\n原公钥指纹：\n{previous}\n\n{text}");
    }
    text
}

/// Display on the GUI thread, after the tray's native event loop has started.
pub fn confirm_trust(request: &TrustRequest) -> bool {
    let result = MessageDialog::new()
        .set_title(if request.previous_fingerprint.is_some() {
            "设备身份已变更"
        } else {
            "允许新设备连接？"
        })
        .set_description(description(request))
        .set_level(if request.previous_fingerprint.is_some() {
            MessageLevel::Warning
        } else {
            MessageLevel::Info
        })
        .set_buttons(MessageButtons::OkCancelCustom(
            ALLOW_BUTTON.into(),
            "拒绝".into(),
        ))
        .show();
    is_approval(result)
}

fn is_approval(result: MessageDialogResult) -> bool {
    matches!(result, MessageDialogResult::Ok)
        || matches!(result, MessageDialogResult::Custom(ref button) if button == ALLOW_BUTTON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_allow_button_can_grant_trust() {
        assert!(is_approval(MessageDialogResult::Ok));
        assert!(is_approval(MessageDialogResult::Custom(
            ALLOW_BUTTON.into()
        )));
        for result in [
            MessageDialogResult::Cancel,
            MessageDialogResult::No,
            MessageDialogResult::Custom("拒绝".into()),
            MessageDialogResult::Custom(String::new()),
        ] {
            assert!(!is_approval(result));
        }
    }

    #[test]
    fn remote_name_cannot_insert_lines_or_direction_overrides_into_the_dialog() {
        assert_eq!(display_name("  测试\n电脑\u{202e}  "), "测试电脑");
        assert_eq!(display_name("\n\r\t"), "未知设备");
        assert_eq!(display_name(&"界".repeat(200)).chars().count(), 80);
    }
}
