//! Byte export of the link handoff. The decision lives in `lockin-policy`.

use prost::Message;

use lockin_policy::{LinkHandoff, handoff};
use lockin_proto::builtin::v1::WebConfig;
use lockin_proto::sync::v1::PolicyBundle;

use crate::{CoreError, decode_error};

/// Encoded handoff for one opened link.
///
/// The line is `pass <private>`, `open <private> <app id>`, or
/// `picker <private> <app id>...`. `<private>` is `LinkPrivateChoice` as an i32.
/// This does not set a private-tab extra.
///
/// # Errors
///
/// Returns [`CoreError::Decode`] when `bundle` is not a `PolicyBundle`.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn link_handoff(bundle: Vec<u8>, url: String) -> Result<String, CoreError> {
    let decoded = PolicyBundle::decode(bundle.as_slice())
        .map_err(|error| decode_error("PolicyBundle", &error))?;
    Ok(encode(&decide(&decoded, &url)))
}

fn decide(bundle: &PolicyBundle, url: &str) -> LinkHandoff {
    handoff(bundle, web_config(bundle).as_ref(), url)
}

fn web_config(bundle: &PolicyBundle) -> Option<WebConfig> {
    bundle.web.clone()
}

fn encode(handoff: &LinkHandoff) -> String {
    let private = i32::from(handoff.private_browsing);
    match &handoff.action {
        lockin_policy::LinkAction::Pass => format!("pass {private}"),
        lockin_policy::LinkAction::Open { browser_app_id, .. } => {
            format!("open {private} {browser_app_id}")
        }
        lockin_policy::LinkAction::Picker { allowed, .. } => {
            let mut line = format!("picker {private}");
            for app_id in allowed {
                line.push(' ');
                line.push_str(app_id);
            }
            line
        }
    }
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use lockin_proto::builtin::v1::{LinkBrowserChoice, LinkOpen, LinkPrivateChoice, WebConfig};
    use lockin_proto::extension::v1::SelectorRef;
    use lockin_proto::policy::v1::{Flow, SelectMode};
    use lockin_proto::sync::v1::PolicyBundle;

    use super::link_handoff;

    const URL: &str = "https://example.com/a";
    const FIREFOX: &str = "org.mozilla.firefox";
    const CHROME: &str = "com.android.chrome";
    const APPS: &str = "lockin.builtin.apps";

    fn allow_flow(ids: &[&str]) -> Flow {
        Flow {
            id: "browsers".into(),
            enabled: true,
            select_mode: i32::from(SelectMode::AllExceptListed),
            selects: ids
                .iter()
                .map(|id| SelectorRef {
                    extension_id: APPS.into(),
                    kind: "app".into(),
                    key: (*id).into(),
                    ..SelectorRef::default()
                })
                .collect(),
            ..Flow::default()
        }
    }

    fn encoded(choice: LinkBrowserChoice, app_id: &str, flows: Vec<Flow>) -> Vec<u8> {
        let web = WebConfig {
            link_open: Some(LinkOpen {
                browser: i32::from(choice),
                browser_app_id: app_id.to_owned(),
                ..LinkOpen::default()
            }),
            ..WebConfig::default()
        };
        PolicyBundle {
            flows,
            web: Some(web),
            ..PolicyBundle::default()
        }
        .encode_to_vec()
    }

    fn line(choice: LinkBrowserChoice, app_id: &str, flows: Vec<Flow>) -> String {
        link_handoff(encoded(choice, app_id, flows), URL.to_owned()).expect("bundle")
    }

    #[test]
    fn fixed_allowed_browser_is_named() {
        let flows = vec![allow_flow(&[FIREFOX, CHROME])];
        assert_eq!(
            line(LinkBrowserChoice::Fixed, FIREFOX, flows),
            format!("open 0 {FIREFOX}")
        );
    }

    #[test]
    fn ask_names_the_picker() {
        let flows = vec![allow_flow(&[FIREFOX])];
        assert_eq!(
            line(LinkBrowserChoice::Ask, "", flows),
            format!("picker 0 {FIREFOX}")
        );
    }

    #[test]
    fn browser_the_flow_does_not_allow_is_not_chosen() {
        let flows = vec![allow_flow(&[FIREFOX])];
        let got = line(LinkBrowserChoice::Fixed, CHROME, flows);
        assert_eq!(got, format!("picker 0 {FIREFOX}"));
        assert!(!got.contains(CHROME));
    }

    #[test]
    fn fixed_with_ask_private_is_a_picker() {
        let web = WebConfig {
            link_open: Some(LinkOpen {
                browser: i32::from(LinkBrowserChoice::Fixed),
                browser_app_id: FIREFOX.to_owned(),
                private_browsing: i32::from(LinkPrivateChoice::Ask),
            }),
            ..WebConfig::default()
        };
        let bundle = PolicyBundle {
            flows: vec![allow_flow(&[FIREFOX])],
            web: Some(web),
            ..PolicyBundle::default()
        };
        let got = link_handoff(bundle.encode_to_vec(), URL.to_owned()).expect("bundle");
        assert_eq!(got, format!("picker 1 {FIREFOX}"));
    }
}
