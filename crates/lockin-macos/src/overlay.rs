//! Block overlay. The Swift host draws an NSPanel; this module names the copy.

use lockin_proto::policy::v1::Verdict;

/// Overlay text the user sees: what, which rule, when it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayCopy {
    pub headline: String,
    pub detail: String,
    pub rule: String,
    pub ends: String,
}

/// Builds overlay copy from a policy verdict.
#[must_use]
pub fn copy_from_verdict(verdict: &Verdict, app_id: &str) -> OverlayCopy {
    let explanation = verdict.explanation.as_ref();
    let headline = explanation
        .map(|e| e.headline.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{app_id} is blocked"));
    let detail = explanation.map(|e| e.detail.clone()).unwrap_or_default();
    let rule = if verdict.flow_id.is_empty() {
        "Lock-In rule".to_owned()
    } else {
        verdict.flow_id.clone()
    };
    let ends = if verdict.ends_at_unix_ms > 0 {
        format!("until {}", verdict.ends_at_unix_ms)
    } else {
        "until the rule ends".to_owned()
    };
    OverlayCopy {
        headline,
        detail,
        rule,
        ends,
    }
}

/// Host command: `overlay show\tapp\theadline\tdetail\trule\tends`
#[must_use]
pub fn show_command(app_id: &str, copy: &OverlayCopy) -> String {
    format!(
        "overlay show\t{app_id}\t{}\t{}\t{}\t{}\n",
        copy.headline, copy.detail, copy.rule, copy.ends
    )
}

/// Host command to hide the panel.
#[must_use]
pub fn hide_command() -> String {
    "overlay hide\n".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_proto::policy::v1::Explanation;

    #[test]
    fn overlay_copy_names_rule_and_end() {
        let verdict = Verdict {
            flow_id: "evening".to_owned(),
            ends_at_unix_ms: 99,
            explanation: Some(Explanation {
                headline: "Chrome is blocked".to_owned(),
                detail: "Evening rule".to_owned(),
                ..Explanation::default()
            }),
            ..Verdict::default()
        };
        let copy = copy_from_verdict(&verdict, "com.google.chrome");
        assert_eq!(copy.headline, "Chrome is blocked");
        assert_eq!(copy.rule, "evening");
        assert!(copy.ends.contains("99"));
        assert!(show_command("com.google.chrome", &copy).starts_with("overlay show"));
    }
}
