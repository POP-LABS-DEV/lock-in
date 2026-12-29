use super::*;

fn smart(words: &str) -> SelectorRef {
    let mut selector = keywords(words);
    selector
        .params
        .insert("browserEnforcement".into(), "smart_filter".into());
    selector
}

fn with_selects(selects: Vec<SelectorRef>) -> Flow {
    Flow { selects, ..rule() }
}

#[test]
fn only_explicit_smart_filter_can_weaken_a_strict_list() {
    for mode in [None, Some("SMART_FILTER"), Some("future")] {
        for words in ["alpha", "alpha|beta"] {
            let mut strict = keywords("alpha");
            if let Some(mode) = mode {
                strict
                    .params
                    .insert("browserEnforcement".into(), mode.into());
            }
            let current = with_selects(vec![strict]);
            let classified = saved(&current, with_selects(vec![smart(words)]));
            assert_eq!(classified.written, current);
            assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
            assert!(classified.pending[0].sentence.contains("Smart Filter"));
        }
    }
}

#[test]
fn tightening_smart_to_strict_needs_no_unlock_unless_a_word_is_lost() {
    let current = with_selects(vec![smart("alpha|beta")]);
    for words in ["alpha|beta", "alpha|beta|gamma"] {
        let next = with_selects(vec![keywords(words)]);
        assert!(saved(&current, next).pending.is_empty());
    }
    let classified = saved(&current, with_selects(vec![keywords("alpha")]));
    assert_eq!(classified.pending[0].sentence, "Stop blocking beta.");
    assert_eq!(classified.written, current);
}

#[test]
fn a_default_scope_round_trip_does_not_turn_an_upgrade_into_a_removal() {
    let mut old = smart("alpha");
    old.params.remove("scanScope");
    let classified = saved(
        &with_selects(vec![old]),
        with_selects(vec![keywords("alpha")]),
    );
    assert!(classified.pending.is_empty());
}

#[test]
fn a_first_word_key_cannot_replace_the_browser_word_list() {
    let current = with_selects(vec![keywords("alpha")]);
    let mut next = current.clone();
    next.selects[0].params.remove("keywords");
    let classified = saved(&current, next);
    assert_eq!(classified.written, current);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
}

#[test]
fn a_separate_tightening_survives_a_mixed_mode_cancellation() {
    let current = with_selects(vec![keywords("alpha|beta"), smart("gamma")]);
    let next = with_selects(vec![keywords("alpha"), smart("gamma|delta")]);
    let classified = saved(&current, next);
    assert_eq!(classified.pending[0].sentence, "Stop blocking beta.");
    assert_eq!(
        classified.written.selects,
        vec![keywords("alpha|beta"), smart("gamma|delta")]
    );
}

#[test]
fn merge_only_combines_lists_of_the_same_mode_and_scope() {
    let mut other = smart("delta");
    other
        .params
        .insert("scanScope".into(), "browsers_only".into());
    let mut flow = with_selects(vec![
        smart("alpha"),
        keywords("alpha"),
        keywords("beta"),
        smart("gamma"),
        other.clone(),
    ]);
    merge_keyword_selects(&mut flow);
    assert_eq!(flow.selects.len(), 3);
    assert_eq!(flow.selects[0].params["keywords"], "alpha|gamma");
    assert_eq!(flow.selects[0].params["browserEnforcement"], "smart_filter");
    assert_eq!(flow.selects[1].params["keywords"], "alpha|beta");
    assert!(!flow.selects[1].params.contains_key("browserEnforcement"));
    assert_eq!(flow.selects[2], other);
}

#[test]
fn mixed_edits_do_not_replace_another_mode_or_hide_a_downgrade() {
    let current = with_selects(vec![keywords("alpha"), smart("beta")]);
    let next = with_selects(vec![keywords("beta"), smart("alpha|gamma")]);
    let classified = saved(&current, next);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert_eq!(classified.written, current);

    let next = with_selects(vec![keywords("alpha|beta")]);
    assert!(saved(&current, next).pending.is_empty());
    let next = with_selects(vec![keywords("alpha"), smart("beta|gamma")]);
    assert!(saved(&current, next).pending.is_empty());
}

#[test]
fn changing_the_target_mode_does_not_obscure_a_downgrade() {
    let current = with_selects(vec![keywords("alpha")]);
    let mut next = with_selects(vec![smart("alpha|beta")]);
    next.select_mode = SelectMode::AllExceptListed.into();
    let classified = saved(&current, next);
    assert_eq!(classified.written, current);
    assert_eq!(classified.pending[0].kind, PendingKind::Loosen);
    assert!(classified.pending[0].sentence.contains("Smart Filter"));
}

#[test]
fn every_app_keyword_conditions_are_not_app_exceptions() {
    let mut current = with_selects(vec![keywords("alpha")]);
    current.select_mode = SelectMode::AllExceptListed.into();
    current.universe = Some(TargetUniverse {
        domain: UniverseDomain::InstalledApps.into(),
        ..TargetUniverse::default()
    });
    let mut next = current.clone();
    next.selects = vec![smart("alpha|beta")];
    let classified = saved(&current, next.clone());
    assert_eq!(classified.written, current);
    current.selects = vec![keywords("alpha|beta")];
    assert!(saved(&next, current).pending.is_empty());
}
