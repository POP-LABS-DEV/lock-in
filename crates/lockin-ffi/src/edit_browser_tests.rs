use super::*;

fn keywords(words: &str, smart: bool) -> SelectorRef {
    let mut selector = SelectorRef {
        extension_id: "lockin.builtin.keyword".into(),
        kind: "keyword".into(),
        key: words.split('|').next().unwrap().into(),
        ..SelectorRef::default()
    };
    selector.params.insert("keywords".into(), words.into());
    if smart {
        selector
            .params
            .insert("browserEnforcement".into(), "smart_filter".into());
    }
    selector
}

fn stored(path: &str) -> Flow {
    read_bundle(Path::new(path)).unwrap().flows.remove(0)
}

#[test]
fn mixed_modes_survive_sync_and_an_unrelated_local_save() {
    let path = dir("keyword-sync");
    seed(&path, DEMO_LEVEL_ID, &flow(), 0);
    let mut remote = read_bundle(Path::new(&path)).unwrap();
    let mixed = vec![keywords("alpha|beta", true), keywords("alpha", false)];
    remote.flows[0].selects.clone_from(&mixed);
    let synced = commit_restore_bundle(path.clone(), remote.encode_to_vec(), 1).unwrap();
    assert_eq!(synced.challenge_id, "");
    let mut local = stored(&path);
    assert_eq!(local.selects, mixed);
    local.title = "Renamed".into();
    let saved = commit_flow_edit(path.clone(), local.encode_to_vec(), false, 2).unwrap();
    assert_eq!(saved.challenge_id, "");
    assert_eq!(stored(&path), local);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn smart_downgrade_survives_sync_and_waits_for_one_local_challenge() {
    let path = dir("keyword-challenge");
    let mut current = flow();
    current.selects = vec![keywords("alpha", false), keywords("beta", true)];
    seed(&path, DEMO_LEVEL_ID, &current, 0);
    let mut next = current.clone();
    next.selects = vec![keywords("alpha|beta|gamma", true)];
    next.title = "Renamed".into();
    let queued = commit_flow_edit(path.clone(), next.encode_to_vec(), false, 1).unwrap();
    assert_eq!(queued.kind, "LOOSEN");
    assert!(queued.sentence.contains("Smart Filter"));
    assert_eq!(stored(&path).selects, current.selects);
    let mut remote = read_bundle(Path::new(&path)).unwrap();
    remote.flows[0] = next.clone();
    commit_restore_bundle(path.clone(), remote.encode_to_vec(), 2).unwrap();
    cancel_pending_edit(path.clone(), queued.challenge_id).unwrap();
    current.title.clone_from(&next.title);
    assert_eq!(stored(&path), current);

    let queued = commit_flow_edit(path.clone(), next.encode_to_vec(), false, 3).unwrap();
    assert_eq!(load_pending(Path::new(&path)).edits.len(), 1);
    let done = finish(&path, &queued.challenge_id, 4, "");
    assert_eq!(done.challenge_id, "");
    assert_eq!(stored(&path), next);
    std::fs::remove_dir_all(path).unwrap();
}
