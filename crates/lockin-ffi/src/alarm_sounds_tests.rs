use std::path::{Path, PathBuf};

use super::{add_alarm_sound, list_alarm_sounds, remove_alarm_sound};
use crate::CoreError;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("lockin-alarm-sounds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.path().join("alarm_sounds"))
            .map(|entries| {
                entries
                    .map(|entry| {
                        entry
                            .expect("entry")
                            .file_name()
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add(dir: &Path, bytes: &[u8], ext: &str, name: &str) -> String {
    add_alarm_sound(
        dir.to_str().expect("utf8").to_owned(),
        bytes.to_vec(),
        ext.to_owned(),
        name.to_owned(),
    )
    .expect("add")
}

#[test]
fn a_sound_is_copied_under_its_uuid_and_listed_with_its_name() {
    let dir = Dir::new("copy");
    let uuid = add(dir.path(), b"ID3chime", "MP3", "  Soft chime  ");

    assert_eq!(uuid.len(), 32);
    assert!(uuid.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(dir.files(), [format!("{uuid}.mp3"), format!("{uuid}.name")]);
    assert_eq!(
        std::fs::read(dir.path().join("alarm_sounds").join(format!("{uuid}.name")))
            .expect("sidecar"),
        b"Soft chime"
    );
    assert_eq!(
        list_alarm_sounds(dir.path().to_str().expect("utf8").to_owned()).expect("list"),
        [super::AlarmSound {
            uuid: uuid.clone(),
            name: "Soft chime".to_owned(),
            ext: "mp3".to_owned(),
        }]
    );
    // The stored copy is what playback reads, so the picked file can go away.
    assert_eq!(
        std::fs::read(dir.path().join("alarm_sounds").join(format!("{uuid}.mp3"))).expect("audio"),
        b"ID3chime"
    );
}

#[test]
fn each_add_gets_its_own_uuid() {
    let dir = Dir::new("distinct");
    let first = add(dir.path(), b"one", "ogg", "One");
    let second = add(dir.path(), b"two", "ogg", "Two");
    assert_ne!(first, second);
    assert_eq!(dir.files().len(), 4);
}

#[test]
fn a_sound_without_a_name_still_lists() {
    let dir = Dir::new("no-name");
    let uuid = add(dir.path(), b"chime", "m4a", "   ");
    assert_eq!(dir.files(), [format!("{uuid}.m4a")]);
    let listed = list_alarm_sounds(dir.path().to_str().expect("utf8").to_owned()).expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].uuid, uuid);
    assert_eq!(listed[0].name, uuid);
}

#[test]
fn removing_a_sound_takes_the_audio_and_the_name() {
    let dir = Dir::new("remove");
    let uuid = add(dir.path(), b"chime", "ogg", "Chime");
    remove_alarm_sound(dir.path().to_str().expect("utf8").to_owned(), uuid.clone())
        .expect("remove");
    assert_eq!(dir.files().len(), 0);
    assert!(
        list_alarm_sounds(dir.path().to_str().expect("utf8").to_owned())
            .expect("list")
            .is_empty()
    );
}

#[test]
fn removing_an_unknown_uuid_is_a_done_delete() {
    let dir = Dir::new("remove-missing");
    add(dir.path(), b"chime", "ogg", "Chime");
    remove_alarm_sound(
        dir.path().to_str().expect("utf8").to_owned(),
        "0".repeat(32),
    )
    .expect("remove");
    assert_eq!(dir.files().len(), 2);
}

#[test]
fn a_sound_over_the_cap_is_refused() {
    let dir = Dir::new("too-big");
    let refused = add_alarm_sound(
        dir.path().to_str().expect("utf8").to_owned(),
        vec![0u8; 10 * 1024 * 1024 + 1],
        "ogg".to_owned(),
        "Huge".to_owned(),
    );
    assert!(matches!(
        refused,
        Err(CoreError::Store { reason }) if reason == "sound_too_big"
    ));
    assert_eq!(dir.files().len(), 0);
}

#[test]
fn an_extension_that_could_escape_the_directory_is_refused() {
    let dir = Dir::new("bad-ext");
    for ext in ["", ".", "../mp3", "mp 3"] {
        let refused = add_alarm_sound(
            dir.path().to_str().expect("utf8").to_owned(),
            b"chime".to_vec(),
            ext.to_owned(),
            "Chime".to_owned(),
        );
        assert!(
            matches!(
                &refused,
                Err(CoreError::Store { reason }) if reason == "bad_sound_ext"
            ),
            "{ext} was accepted"
        );
    }
    assert_eq!(dir.files().len(), 0);
}

#[test]
fn a_uuid_that_is_not_an_id_is_refused() {
    let dir = Dir::new("bad-uuid");
    for uuid in ["", " ", "../policy_store", "a/b"] {
        let refused = remove_alarm_sound(
            dir.path().to_str().expect("utf8").to_owned(),
            uuid.to_owned(),
        );
        assert!(
            matches!(
                &refused,
                Err(CoreError::Store { reason }) if reason == "bad_sound_uuid"
            ),
            "{uuid} was accepted"
        );
    }
}

#[test]
fn an_empty_store_lists_nothing() {
    let dir = Dir::new("empty");
    assert!(
        list_alarm_sounds(dir.path().to_str().expect("utf8").to_owned())
            .expect("list")
            .is_empty()
    );
    remove_alarm_sound(
        dir.path().to_str().expect("utf8").to_owned(),
        "0".repeat(32),
    )
    .expect("remove");
}
