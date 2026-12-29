//! One `keywords` statement per selector, including its own scan scope and browser response.

use lockin_proto::extension::v1::SelectorRef;

use super::decompile::quote;
use crate::edit_keywords::{
    BROWSER_ENFORCEMENT, EXEMPT_PACKAGES, SCAN_PACKAGES, SCAN_SCOPE, SMART_FILTER, is_smart,
    keyword_words, write_keyword_words,
};
use crate::select::{KEYWORD_EXTENSION, KEYWORD_KIND};

pub(super) fn compile(
    words: &[String],
    scope: &str,
    scan: &[String],
    exempt: &[String],
    smart: bool,
) -> SelectorRef {
    let scope = match scope {
        "only_listed" | "onlyListed" | "selected_packages_only" => "selected_packages_only",
        "browsers_only" => "browsers_only",
        _ => "all_except_exempt",
    };
    let mut selector = SelectorRef {
        extension_id: KEYWORD_EXTENSION.into(),
        kind: KEYWORD_KIND.into(),
        params: [
            (SCAN_SCOPE.into(), scope.into()),
            (SCAN_PACKAGES.into(), scan.join(",")),
            (EXEMPT_PACKAGES.into(), exempt.join(",")),
        ]
        .into(),
        ..SelectorRef::default()
    };
    if smart {
        selector
            .params
            .insert(BROWSER_ENFORCEMENT.into(), SMART_FILTER.into());
    }
    write_keyword_words(&mut selector, words);
    selector
}

pub(super) fn decompile(selector: &SelectorRef) -> String {
    // Older DSL output used the apps extension, newline lists and snake_case scan keys.
    let param = |key: &str, legacy: &str| {
        selector
            .params
            .get(key)
            .or_else(|| selector.params.get(legacy))
            .map_or("", String::as_str)
    };
    let mut options = Vec::new();
    match param(SCAN_SCOPE, "scan_scope") {
        "selected_packages_only" => options.push("scope: only_listed".into()),
        "browsers_only" => options.push("scope: browsers_only".into()),
        _ => {}
    }
    for (option, packages) in [
        ("scan", param(SCAN_PACKAGES, "scan_packages")),
        ("exempt", param(EXEMPT_PACKAGES, "exempt_packages")),
    ] {
        if !packages.is_empty() {
            let items = packages.split(',').map(quote).collect::<Vec<_>>();
            options.push(format!("{option}: [{}]", items.join(", ")));
        }
    }
    if is_smart(selector) {
        options.push(format!("browser: {SMART_FILTER}"));
    }
    let words = keyword_words(selector);
    let quoted = if selector.extension_id == "lockin.builtin.apps" {
        words
            .iter()
            .flat_map(|word| word.lines().map(quote))
            .collect::<Vec<_>>()
    } else {
        words.iter().map(|word| quote(word)).collect()
    };
    if options.is_empty() {
        format!("keywords [{}]", quoted.join(", "))
    } else {
        format!("keywords [{}] ({})", quoted.join(", "), options.join(", "))
    }
}
