use super::*;
use lockin_proto::extension::v1::{ExtensionChoice, ExtensionManifest, InstalledExtension};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lockin-lists-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

fn fixture(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fmhy")
        .join(name);
    std::fs::read_to_string(path).expect("fixture")
}

fn seed(dir: &Path, config: &WebConfig) {
    let bundle = PolicyBundle {
        web: Some(config.clone()),
        ..PolicyBundle::default()
    };
    crate::flow_edit::write_bundle(dir, &bundle.encode_to_vec()).expect("bundle");
}

#[test]
fn hosts_lines_skip_comments_easylist_and_the_skip_list() {
    let hosts = parse_hosts(
        "\
# comment
0.0.0.0 Ads.Example
127.0.0.1 blocked.example
bare.example
||easylist.example^
0.0.0.0 reddit.com
0.0.0.0 a.github.com
",
    );
    assert_eq!(
        hosts,
        vec![
            "ads.example".to_owned(),
            "bare.example".to_owned(),
            "blocked.example".to_owned(),
        ]
    );
}

#[test]
fn a_mapped_index_matches_a_subdomain_and_the_same_hash_skips_the_rewrite() {
    let dir = temp("map");
    seed(&dir, &WebConfig::default());
    let body = list_path(&dir, "ads.body.tmp");
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(&body, b"0.0.0.0 ads.example\n").expect("body");
    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "ads".to_owned(),
        String::new(),
        10,
    )
    .expect("sync");
    let index = lockin_netcore::HostIndex::map(&list_path(&dir, "ads.idx")).expect("idx");
    assert!(index.contains("a.ads.example"));
    assert!(!index.contains("example"));
    let first = std::fs::read(list_path(&dir, "ads.idx")).expect("bytes");
    let idx = list_path(&dir, "ads.idx");
    let stale = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options()
        .write(true)
        .open(&idx)
        .expect("idx")
        .set_modified(stale)
        .expect("stamp");
    std::fs::write(&body, b"0.0.0.0 ads.example\n").expect("body");
    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "ads".to_owned(),
        String::new(),
        20,
    )
    .expect("again");
    assert_eq!(std::fs::read(&idx).expect("bytes"), first);
    let refreshed = std::fs::metadata(&idx)
        .expect("meta")
        .modified()
        .expect("mtime");
    assert!(refreshed > stale, "unchanged index must refresh its mtime");
    assert!(!body.exists());
    assert!(!list_path(&dir, "ads.err").exists());
    let web = web_config(&load_bundle(&dir).expect("bundle")).expect("web");
    assert_eq!(web.lists, []);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_oversized_body_keeps_the_old_index() {
    let dir = temp("cap");
    seed(&dir, &WebConfig::default());
    let idx = list_path(&dir, "ads.idx");
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(&idx, b"keep").expect("idx");
    let body = list_path(&dir, "ads.body.tmp");
    let file = std::fs::File::create(&body).expect("body");
    file.set_len(MAX_BODY + 1).expect("len");
    drop(file);
    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "ads".to_owned(),
        String::new(),
        99,
    )
    .expect("sync");
    assert_eq!(
        std::fs::read_to_string(list_path(&dir, "ads.err")).expect("err"),
        "too_large"
    );
    assert_eq!(std::fs::read(&idx).expect("idx"), b"keep");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmhy_splits_anime_movies_and_tv_and_skips_the_listed_hosts() {
    let parsed = parse_fmhy(
        "\
## ► Anime Streaming
- [A](https://anime.example/watch)
- [Talk](https://reddit.com/r/anime)
- [Code](https://www.github.com/fmhy)
- [Plain](http://nope.example/x)
## ► Movies
- [M](https://movies.example/title)
## ► Live TV
- [T](https://tv.example/live)
## Download
- [D](https://download.example)
",
    );
    assert_eq!(parsed["anime-streaming"].0, "Anime Streaming");
    assert_eq!(
        parsed["anime-streaming"].1,
        vec!["anime.example".to_owned()]
    );
    assert_eq!(parsed["movies"].1, vec!["movies.example".to_owned()]);
    assert_eq!(parsed["live-tv"].1, vec!["tv.example".to_owned()]);
    assert_eq!(parsed["download"].1, vec!["download.example".to_owned()]);
}

#[test]
fn a_level_three_line_stays_in_its_parent_heading() {
    let parsed = parse_fmhy(
        "\
# ► Torrent Sites
- [A](https://a.example/)
### ▷ Deeper
- [B](https://b.example/)
",
    );
    assert_eq!(parsed.len(), 1);
    assert_eq!(
        parsed["torrent-sites"].1,
        vec!["a.example".to_owned(), "b.example".to_owned()]
    );
}

#[test]
fn the_torrenting_page_keeps_level_one_headings_and_drops_cross_references() {
    let parsed = parse_fmhy(&fixture("torrenting_excerpt.md"));
    assert_eq!(parsed.len(), 6);
    assert_eq!(parsed["torrent-sites"].0, "Torrent Sites");
    assert!(
        parsed["torrent-sites"]
            .1
            .contains(&"rutracker.org".to_owned())
    );
    assert!(parsed["torrent-sites"].1.contains(&"1337x.to".to_owned()));
    assert_eq!(parsed["aggregators"].0, "Aggregators");
    assert!(parsed["aggregators"].1.contains(&"knaben.org".to_owned()));
    assert_eq!(parsed["torrent-clients"].0, "Torrent Clients");
    assert_eq!(parsed["private-trackers"].0, "Private Trackers");
    // A cross-reference heading has no links of its own, so it is not a sub-list.
    for id in parsed.keys() {
        assert!(!id.contains("video-sites"), "{id}");
        assert!(!id.contains("anime-sites"), "{id}");
    }
    // Nothing on the skip list, and no subdomain of it, reaches any sub-list.
    for (_title, hosts) in parsed.values() {
        for host in hosts {
            assert!(!skipped(host), "{host}");
        }
    }
    // Every host under qBittorrent Tools is github.com, so the heading yields nothing.
    assert!(!parsed.contains_key("qbittorrent-tools"));
    assert!(parsed["torrent-sites"].1.contains(&"rutor.is".to_owned()));
    // http:// is not a link this parser reads, so rutracker.wiki is not a host.
    assert!(
        !parsed["torrent-sites"]
            .1
            .contains(&"rutracker.wiki".to_owned())
    );
}

/// The live video page has grown past the 15 headings plan 11 counted, so the fixture is a
/// trimmed copy of its first four level 1 sections and the count is the fixture's.
#[test]
fn the_video_page_gives_one_sub_list_per_heading() {
    let parsed = parse_fmhy(&fixture("video_excerpt.md"));
    assert_eq!(parsed.len(), 23);
    assert!(parsed.contains_key("anime-streaming"));
    assert_eq!(parsed["anime-streaming"].0, "Anime Streaming");
    assert_eq!(parsed["stream-aggregators"].0, "Stream Aggregators");
    // A level 1 heading with links of its own is a sub-list like any other.
    assert_eq!(parsed["specialty-streaming"].0, "Specialty Streaming");
    assert!(
        parsed["specialty-streaming"]
            .1
            .contains(&"vimeo.com".to_owned())
    );
    // The cross-reference heading at the end yields nothing.
    for id in parsed.keys() {
        assert!(!id.contains("educational-downloading"), "{id}");
    }
}

#[test]
fn removing_the_extension_deletes_its_index_and_a_browser_save_does_not() {
    let dir = temp("drop");
    seed(&dir, &WebConfig::default());
    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle.extensions.push(InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: "lock-in.extension.list.ads".to_owned(),
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    });
    crate::flow_edit::write_bundle(&dir, &bundle.encode_to_vec()).expect("write");
    let idx = list_path(&dir, "ads.idx");
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(&idx, b"keep").expect("idx");
    crate::bundle_edit::apply_web_config(
        dir.to_string_lossy().into_owned(),
        WebConfig::default().encode_to_vec(),
        0,
    )
    .expect("save");
    assert!(idx.exists());
    delete_list_files(&dir, "lock-in.extension.list.ads");
    assert!(!idx.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmhy_indexes_every_heading_and_a_removed_list_matches_nothing() {
    let dir = temp("anime");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "fmhy-video.body.tmp"),
        "\
## ► Anime Streaming
- [A](https://anime.example/watch)
## ► Movies
- [M](https://movies.example/title)
",
    )
    .expect("body");
    note_site_list_dir(dir.to_string_lossy().into_owned());
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "video".to_owned(),
        String::new(),
        50,
    )
    .expect("fmhy");
    assert!(
        lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy-video-anime-streaming.idx"))
            .expect("type")
            .contains("anime.example")
    );
    let union = lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy.idx")).expect("union");
    assert!(union.contains("anime.example"));
    assert!(union.contains("movies.example"));
    assert_eq!(
        media_headings(dir.to_string_lossy().into_owned())
            .iter()
            .map(|row| row.id.clone())
            .collect::<Vec<_>>(),
        vec![
            "media.video.anime-streaming".to_owned(),
            "media.video.movies".to_owned()
        ]
    );
    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.media"));
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.ads"));
    bundle.flows.push(crate::flows::selector_flow(
        "fmhy",
        "FMHY",
        "lock-in.extension.list.media",
        LIST_KIND,
        "media",
        "Free media is blocked.",
        "detail",
    ));
    bundle.flows.push(crate::flows::selector_flow(
        "ads",
        "Ads",
        "lock-in.extension.list.ads",
        LIST_KIND,
        "ads",
        "Ads are blocked.",
        "detail",
    ));
    let indexes = blocking_indexes(&bundle, &EvalContext::default());
    assert_eq!(indexes.len(), 1);
    assert!(indexes[0].0.contains("a.anime.example"));
    assert!(indexes[0].0.contains("movies.example"));
    bundle.extensions.retain(|row| {
        row.manifest.as_ref().map(|manifest| manifest.id.as_str())
            != Some("lock-in.extension.list.media")
    });
    assert_eq!(blocking_indexes(&bundle, &EvalContext::default()).len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_rule_on_one_fmhy_heading_blocks_only_that_headings_hosts() {
    let dir = temp("heading");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "fmhy-video.body.tmp"),
        "\
## ► Anime Streaming
- [A](https://anime.example/watch)
## ► Movies
- [M](https://movies.example/title)
",
    )
    .expect("body");
    note_site_list_dir(dir.to_string_lossy().into_owned());
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "video".to_owned(),
        String::new(),
        50,
    )
    .expect("fmhy");
    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.media"));
    bundle.flows.push(crate::flows::selector_flow(
        "anime",
        "Anime Streaming",
        "lock-in.extension.list.media",
        LIST_KIND,
        "media.video.anime-streaming",
        "Anime streaming is blocked.",
        "detail",
    ));
    let indexes = blocking_indexes(&bundle, &EvalContext::default());
    assert_eq!(indexes.len(), 1);
    assert!(indexes[0].0.contains("anime.example"));
    assert!(!indexes[0].0.contains("movies.example"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn each_fmhy_page_keeps_its_own_headings_and_the_union_holds_both_pages() {
    let dir = temp("pages");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "fmhy-video.body.tmp"),
        "## ► Torrent Sites\n- [V](https://video.example/)\n",
    )
    .expect("video");
    std::fs::write(
        list_path(&dir, "fmhy-torrenting.body.tmp"),
        fixture("torrenting_excerpt.md"),
    )
    .expect("torrenting");
    note_site_list_dir(dir.to_string_lossy().into_owned());
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "video".to_owned(),
        String::new(),
        50,
    )
    .expect("video");
    // The union is only the video page until the second page lands.
    let video_only = lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy.idx")).expect("union");
    assert!(video_only.contains("video.example"));
    assert!(!video_only.contains("rutracker.org"));
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "torrenting".to_owned(),
        String::new(),
        51,
    )
    .expect("torrenting");
    let union = lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy.idx")).expect("union");
    assert!(union.contains("video.example"));
    assert!(union.contains("rutracker.org"));
    // The same heading name on both pages stays two sub-lists.
    let video_sites =
        lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy-video-torrent-sites.idx"))
            .expect("video heading");
    assert!(video_sites.contains("video.example"));
    assert!(!video_sites.contains("rutracker.org"));
    let torrent_sites =
        lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy-torrenting-torrent-sites.idx"))
            .expect("torrenting heading");
    assert!(torrent_sites.contains("rutracker.org"));
    assert!(!torrent_sites.contains("video.example"));
    let headings = media_headings(dir.to_string_lossy().into_owned());
    assert_eq!(headings.len(), 7);
    assert_eq!(headings[0].id, "media.video.torrent-sites");
    assert_eq!(headings[0].page, "video");
    assert_eq!(headings[0].title, "Torrent Sites");
    assert_eq!(headings[1].id, "media.torrenting.aggregators");
    assert!(
        headings
            .iter()
            .any(|row| row.id == "media.torrenting.torrent-sites"
                && row.page == "torrenting"
                && row.title == "Torrent Sites")
    );
    assert!(!list_path(&dir, "fmhy-video.body.tmp").exists());
    assert!(!list_path(&dir, "fmhy-torrenting.body.tmp").exists());
    // A page the phone never synced contributes no headings.
    std::fs::remove_file(list_path(&dir, "fmhy-torrenting.heads")).expect("heads");
    assert_eq!(media_headings(dir.to_string_lossy().into_owned()).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_fmhy_page_keeps_the_previous_index_and_deletes_the_body() {
    let dir = temp("fmhy-err");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "fmhy-video.body.tmp"),
        "## ► Anime Streaming\n- [A](https://anime.example/watch)\n",
    )
    .expect("body");
    note_site_list_dir(dir.to_string_lossy().into_owned());
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "video".to_owned(),
        String::new(),
        50,
    )
    .expect("fmhy");
    std::fs::write(
        list_path(&dir, "fmhy-video.body.tmp"),
        "## ► Other\n- [O](https://other.example/)\n",
    )
    .expect("body");
    sync_fmhy(
        dir.to_string_lossy().into_owned(),
        "video".to_owned(),
        "http_500".to_owned(),
        51,
    )
    .expect("fmhy");
    assert_eq!(
        std::fs::read_to_string(list_path(&dir, "fmhy.err")).expect("err"),
        "http_500"
    );
    assert!(!list_path(&dir, "fmhy-video.body.tmp").exists());
    assert!(
        lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy-video-anime-streaming.idx"))
            .expect("type")
            .contains("anime.example")
    );
    assert!(lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy-video-other.idx")).is_none());
    assert!(lockin_netcore::HostIndex::map(&list_path(&dir, "fmhy.idx")).is_some());
    // An unknown page is refused before it can name a file.
    assert!(
        sync_fmhy(
            dir.to_string_lossy().into_owned(),
            "../escape".to_owned(),
            String::new(),
            52
        )
        .is_err()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_firefox_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let dir = temp("walk");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "ads.idx"),
        lockin_netcore::encode_hosts(&["ads.example".to_owned()]),
    )
    .expect("idx");
    note_site_list_dir(dir.to_string_lossy().into_owned());
    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.ads"));
    bundle
        .extensions
        .push(walk_companion("lockin.user.browser.firefox", true));
    bundle.flows.push(crate::flows::selector_flow(
        "ads",
        "Ads",
        "lock-in.extension.list.ads",
        LIST_KIND,
        "ads",
        "Ads are blocked.",
        "detail",
    ));
    let ctx = EvalContext::default();
    let nodes = [WindowHost {
        class_name: "android.widget.TextView",
        text: "https://ads.example/watch",
        content_desc: "",
        view_id: "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
    }];
    let hit = webview_list_refs(&bundle, &ctx, &nodes);
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].extension_id, "lock-in.extension.list.ads");
    assert_eq!(hit[0].key, "ads");

    // Compose toolbar ADDRESSBAR_URL_BOX with Fenix content description
    let compose_nodes = [WindowHost {
        class_name: "android.view.View",
        text: "",
        content_desc: " ads.example. Search or enter address",
        view_id: "ADDRESSBAR_URL_BOX",
    }];
    let compose_hit = webview_list_refs(&bundle, &ctx, &compose_nodes);
    assert_eq!(compose_hit.len(), 1);
    assert_eq!(compose_hit[0].extension_id, "lock-in.extension.list.ads");

    // Mozilla toolbar_text view ID
    let toolbar_nodes = [WindowHost {
        class_name: "android.widget.TextView",
        text: "ads.example",
        content_desc: "",
        view_id: "org.mozilla.firefox:id/toolbar_text",
    }];
    assert_eq!(webview_list_refs(&bundle, &ctx, &toolbar_nodes).len(), 1);

    // Qwant Liberty url_bar_title view ID
    let qwant_nodes = [WindowHost {
        class_name: "android.widget.TextView",
        text: "ads.example",
        content_desc: "",
        view_id: "com.qwant.liberty:id/url_bar_title",
    }];
    assert_eq!(webview_list_refs(&bundle, &ctx, &qwant_nodes).len(), 1);

    bundle.extensions.pop();
    bundle
        .extensions
        .push(walk_companion("lockin.user.browser.firefox", false));
    assert_eq!(webview_list_refs(&bundle, &ctx, &nodes), []);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_chromium_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let mut bundle = PolicyBundle {
        web: Some(WebConfig::default()),
        ..PolicyBundle::default()
    };
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.chromium", true));
    // Every Chromium-class browser exposes the same url_bar resource name.
    let view_ids = [
        "com.android.chrome:id/url_bar",
        "com.brave.browser:id/url_bar",
        "com.microsoft.emmx:id/url_bar",
        "com.vivaldi.browser:id/url_bar",
        "net.quetta.browser:id/url_bar",
        "site.mises.browser_stable:id/url_bar",
    ];
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "example.com",
            content_desc: "",
            view_id,
        }];
        assert_eq!(
            page_hosts(&bundle, &nodes),
            vec!["example.com".to_owned()],
            "{view_id}"
        );
    }

    bundle.extensions.pop();
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.chromium", false));
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "example.com",
            content_desc: "",
            view_id,
        }];
        assert!(page_hosts(&bundle, &nodes).is_empty(), "{view_id}");
    }
}

#[test]
fn a_samsung_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let mut bundle = PolicyBundle {
        web: Some(WebConfig::default()),
        ..PolicyBundle::default()
    };
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.samsung", true));
    let view_ids = [
        "com.sec.android.app.sbrowser:id/location_bar_edit_text",
        "com.sec.android.app.sbrowser.beta:id/location_bar_edit_text",
    ];
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "\u{200e}example.com",
            content_desc: "",
            view_id,
        }];
        assert_eq!(
            page_hosts(&bundle, &nodes),
            vec!["example.com".to_owned()],
            "{view_id}"
        );
    }

    bundle.extensions.pop();
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.samsung", false));
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "\u{200e}example.com",
            content_desc: "",
            view_id,
        }];
        assert!(page_hosts(&bundle, &nodes).is_empty(), "{view_id}");
    }
}

#[test]
fn an_opera_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let mut bundle = PolicyBundle {
        web: Some(WebConfig::default()),
        ..PolicyBundle::default()
    };
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.opera", true));
    let view_ids = [
        "com.opera.browser:id/url_field",
        "com.opera.browser.beta:id/url_field",
        "com.opera.mini.native:id/url_field",
        "com.opera.mini.native.beta:id/url_field",
    ];
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "example.com",
            content_desc: "",
            view_id,
        }];
        assert_eq!(
            page_hosts(&bundle, &nodes),
            vec!["example.com".to_owned()],
            "{view_id}"
        );
    }

    bundle.extensions.pop();
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.opera", false));
    for view_id in view_ids {
        let nodes = [WindowHost {
            class_name: "android.widget.EditText",
            text: "example.com",
            content_desc: "",
            view_id,
        }];
        assert!(page_hosts(&bundle, &nodes).is_empty(), "{view_id}");
    }
}

#[test]
fn a_duckduckgo_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let mut bundle = PolicyBundle {
        web: Some(WebConfig::default()),
        ..PolicyBundle::default()
    };
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.duckduckgo", true));
    let nodes = [WindowHost {
        class_name: "android.widget.EditText",
        text: "example.com",
        content_desc: "",
        view_id: "com.duckduckgo.mobile.android:id/omnibarTextInput",
    }];
    assert_eq!(page_hosts(&bundle, &nodes), vec!["example.com".to_owned()]);
    let bottom = [WindowHost {
        class_name: "android.widget.EditText",
        text: "example.com",
        content_desc: "",
        view_id: "com.duckduckgo.mobile.android:id/omnibarTextInputBottom",
    }];
    assert_eq!(page_hosts(&bundle, &bottom), vec!["example.com".to_owned()]);
    let catcher = [WindowHost {
        class_name: "android.view.View",
        text: "example.com",
        content_desc: "",
        view_id: "com.duckduckgo.mobile.android:id/omnibarTextInputClickCatcher",
    }];
    assert_eq!(page_hosts(&bundle, &catcher).len(), 0);

    bundle.extensions.pop();
    bundle.extensions.push(walk_companion(
        "lock-in.extension.browser.duckduckgo",
        false,
    ));
    assert_eq!(page_hosts(&bundle, &nodes).len(), 0);
}

#[test]
fn a_jelly_walk_reads_the_address_bar_only_when_that_companion_is_on() {
    let mut bundle = PolicyBundle {
        web: Some(WebConfig::default()),
        ..PolicyBundle::default()
    };
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.jelly", true));
    let nodes = [WindowHost {
        class_name: "android.widget.AutoCompleteTextView",
        text: "http://example.com/",
        content_desc: "",
        view_id: "org.lineageos.jelly:id/autoCompleteTextView",
    }];
    assert_eq!(page_hosts(&bundle, &nodes), vec!["example.com".to_owned()]);

    // Find-in-page and the appcompat search widget are not the address bar.
    for view_id in [
        "org.lineageos.jelly:id/search_bar",
        "org.lineageos.jelly:id/searchEditText",
        "org.lineageos.jelly:id/urlBarLayout",
        "com.example.app:id/autoCompleteTextView",
    ] {
        let other = [WindowHost {
            class_name: "android.widget.EditText",
            text: "example.com",
            content_desc: "",
            view_id,
        }];
        assert!(page_hosts(&bundle, &other).is_empty(), "{view_id}");
    }

    bundle.extensions.pop();
    bundle
        .extensions
        .push(walk_companion("lock-in.extension.browser.jelly", false));
    assert_eq!(page_hosts(&bundle, &nodes).len(), 0);
}

fn installed_list(id: &str) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    }
}

fn walk_companion(id: &str, on: bool) -> InstalledExtension {
    let choices = if on {
        vec![ExtensionChoice {
            key: WALK.to_owned(),
            label: "URL walk".to_owned(),
        }]
    } else {
        Vec::new()
    };
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            ..ExtensionManifest::default()
        }),
        config: ExtensionPack {
            choices,
            ..ExtensionPack::default()
        }
        .encode_to_vec(),
        ..InstalledExtension::default()
    }
}

#[test]
fn site_collection_sync_extracts_only_its_headings_and_retains_index() {
    let dir = temp("collection");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "anime-sites.body.tmp"),
        fixture("video_excerpt.md"),
    )
    .expect("video body");
    std::fs::write(
        list_path(&dir, "torrent-sites.body.tmp"),
        fixture("torrenting_excerpt.md"),
    )
    .expect("torrenting body");

    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "anime-sites".to_owned(),
        String::new(),
        100,
    )
    .expect("sync anime-sites");
    let anime_idx = lockin_netcore::HostIndex::map(&list_path(&dir, "anime-sites.idx"))
        .expect("anime-sites.idx");
    let parsed_video = parse_fmhy(&fixture("video_excerpt.md"));
    for host in &parsed_video["anime-streaming"].1 {
        assert!(anime_idx.contains(host), "missing anime host {host}");
    }
    // Hosts only in stream-aggregators must not appear in anime-sites.
    for host in &parsed_video["stream-aggregators"].1 {
        if !parsed_video["anime-streaming"].1.contains(host) {
            assert!(!anime_idx.contains(host), "unexpected host {host}");
        }
    }

    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "torrent-sites".to_owned(),
        String::new(),
        101,
    )
    .expect("sync torrent-sites");
    let torrent_idx = lockin_netcore::HostIndex::map(&list_path(&dir, "torrent-sites.idx"))
        .expect("torrent-sites.idx");
    assert!(torrent_idx.contains("rutracker.org"));
    assert!(torrent_idx.contains("knaben.org"));

    // retain_indexes keeps enabled site collection indexes and drops uninstalled ones.
    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.anime-sites"));
    crate::flow_edit::write_bundle(&dir, &bundle.encode_to_vec()).expect("write");
    retain_indexes(&dir, &WebConfig::default());
    assert!(list_path(&dir, "anime-sites.idx").exists());
    assert!(!list_path(&dir, "torrent-sites.idx").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn list_refs_and_blocking_indexes_respect_host_and_wildcard_exceptions() {
    let dir = temp("list-except");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "anime-sites.idx"),
        lockin_netcore::encode_hosts(&[
            "anime.example".to_owned(),
            "docs.google.com".to_owned(),
            "mit.edu".to_owned(),
            "reddit.com".to_owned(),
            "safe.good.example".to_owned(),
        ]),
    )
    .expect("idx");
    note_site_list_dir(dir.to_string_lossy().into_owned());

    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.anime-sites"));
    bundle
        .extensions
        .push(walk_companion("lockin.user.browser.firefox", true));
    let mut flow = crate::flows::selector_flow(
        "anime",
        "Anime Sites",
        "lock-in.extension.list.anime-sites",
        LIST_KIND,
        "anime-sites",
        "Anime sites are blocked.",
        "detail",
    );
    flow.exceptions = vec![
        SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: HOST_KIND.to_owned(),
            key: "docs.google.com".to_owned(),
            ..SelectorRef::default()
        },
        SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: HOST_KIND.to_owned(),
            key: "*.edu".to_owned(),
            ..SelectorRef::default()
        },
        SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: HOST_KIND.to_owned(),
            key: "*good*".to_owned(),
            ..SelectorRef::default()
        },
        // Path-scoped exception must NOT exempt the whole host at DNS/list-ref level.
        SelectorRef {
            extension_id: "lockin.builtin.web".to_owned(),
            kind: HOST_KIND.to_owned(),
            key: "reddit.com/r/rust".to_owned(),
            ..SelectorRef::default()
        },
    ];
    bundle.flows.push(flow);
    let ctx = EvalContext::default();

    // blocking_indexes: path-less domain & *.edu become skip entries; path-scoped and *good* do not.
    let indexes = blocking_indexes(&bundle, &ctx);
    assert_eq!(indexes.len(), 1);
    assert_eq!(
        indexes[0].1,
        vec!["docs.google.com".to_owned(), "edu".to_owned()]
    );

    // browser_page_list_refs: exempted hosts/wildcards produce no list selector; others do.
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "docs.google.com").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "cs.mit.edu").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "safe.good.example").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "anime.example").len(),
        1
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "reddit.com").len(),
        1
    );

    // webview_list_refs: exempted hosts in address bar are skipped, non-exempted still match.
    let exempt_nodes = [WindowHost {
        class_name: "android.widget.TextView",
        text: "https://docs.google.com/document/d/1",
        content_desc: "",
        view_id: "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
    }];
    assert_eq!(webview_list_refs(&bundle, &ctx, &exempt_nodes).len(), 0);

    let blocked_nodes = [WindowHost {
        class_name: "android.widget.TextView",
        text: "https://anime.example/watch",
        content_desc: "",
        view_id: "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
    }];
    assert_eq!(webview_list_refs(&bundle, &ctx, &blocked_nodes).len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_list_allow_leaves_that_host_open_on_every_rule() {
    let dir = temp("list-allow");
    seed(
        &dir,
        &WebConfig {
            lists: vec![lockin_proto::builtin::v1::BlocklistSubscription {
                id: "porn".to_owned(),
                title: "Adult".to_owned(),
                allowed_hosts: vec!["thp.ca".to_owned()],
                ..lockin_proto::builtin::v1::BlocklistSubscription::default()
            }],
            ..WebConfig::default()
        },
    );
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");
    std::fs::write(
        list_path(&dir, "porn.idx"),
        lockin_netcore::encode_hosts(&["thp.ca".to_owned(), "pornhub.example".to_owned()]),
    )
    .expect("idx");
    note_site_list_dir(dir.to_string_lossy().into_owned());

    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.porn"));
    bundle.flows.push(crate::flows::selector_flow(
        "site-blocks",
        "Site Blocks",
        "lock-in.extension.list.porn",
        LIST_KIND,
        "porn",
        "Adult sites are blocked.",
        "close",
    ));
    let ctx = EvalContext::default();

    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "thp.ca").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "mychart.thp.ca").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "www.thp.ca").len(),
        0
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "pornhub.example").len(),
        1
    );
    let indexes = blocking_indexes(&bundle, &ctx);
    assert_eq!(indexes.len(), 1);
    assert_eq!(indexes[0].1, vec!["thp.ca".to_owned()]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmhy_and_blocklist_parsers_skip_discord_gg_and_community_links() {
    let md = "\
## Anime Streaming
* [AnimeSite](https://anime.example) - [Discord](https://discord.gg/abc123), [CDN](https://cdn.discordapp.com/icon.png), [TG](https://telegram.dog/channel), [Git](https://gitlab.com/org/repo)
";
    let parsed = parse_fmhy(md);
    let (_, hosts) = parsed.get("anime-streaming").expect("section");
    assert_eq!(hosts, &vec!["anime.example".to_owned()]);

    let hosts_txt = "\
0.0.0.0 pirate.example
0.0.0.0 discord.gg
0.0.0.0 gateway.discord.gg
0.0.0.0 discordapp.com
0.0.0.0 media.discordapp.net
";
    assert_eq!(parse_hosts(hosts_txt), vec!["pirate.example".to_owned()]);
}

#[test]
fn suspected_nsfw_host_checks_local_porn_index_and_heuristics() {
    let dir = std::env::temp_dir().join(format!("lockin-nsfw-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(dir.join(LIST_DIR));
    std::fs::write(
        list_path(&dir, "porn.idx"),
        lockin_netcore::encode_hosts(&["hidden-adult.example".to_owned()]),
    )
    .unwrap();
    let files = dir.to_string_lossy().into_owned();

    // Matches local porn.idx (exact and subdomain)
    assert!(is_suspected_nsfw_host(
        files.clone(),
        "hidden-adult.example".to_owned()
    ));
    assert!(is_suspected_nsfw_host(
        files.clone(),
        "https://www.m.hidden-adult.example/watch?v=1".to_owned()
    ));
    // Matches explicit TLD and token heuristics even without porn.idx entry
    assert!(is_suspected_nsfw_host(
        files.clone(),
        "anything.xxx".to_owned()
    ));
    assert!(is_suspected_nsfw_host(
        files.clone(),
        "pornhub.com".to_owned()
    ));
    assert!(is_suspected_nsfw_host(
        files.clone(),
        "rule34.paheal.net".to_owned()
    ));
    // Safe mainstream hosts stay allowed
    assert!(!is_suspected_nsfw_host(
        files.clone(),
        "instagram.com".to_owned()
    ));
    assert!(!is_suspected_nsfw_host(
        files.clone(),
        "essex.ac.uk".to_owned()
    ));
    assert!(!is_suspected_nsfw_host(files, "chess.com".to_owned()));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn anime_sites_blocks_miruro_tv_even_when_fmhy_omits_it_and_on_stale_index() {
    let dir = temp("miruro-tv");
    seed(&dir, &WebConfig::default());
    std::fs::create_dir_all(dir.join(LIST_DIR)).expect("folder");

    // 1. Fresh sync from FMHY excerpt that omits miruro.tv still indexes miruro.tv.
    std::fs::write(
        list_path(&dir, "anime-sites.body.tmp"),
        fixture("video_excerpt.md"),
    )
    .expect("video body");
    sync_blocklist(
        dir.to_string_lossy().into_owned(),
        "anime-sites".to_owned(),
        String::new(),
        100,
    )
    .expect("sync anime-sites");
    let synced_idx = lockin_netcore::HostIndex::map(&list_path(&dir, "anime-sites.idx"))
        .expect("anime-sites.idx");
    assert!(synced_idx.contains("miruro.tv"));
    assert!(synced_idx.contains("www.miruro.tv"));
    assert!(!synced_idx.contains("example.com"));
    assert!(!synced_idx.contains("notmiruro.tv"));

    // 2. Stale anime-sites.idx without miruro.tv still blocks miruro.tv across browser,
    //    webview walk, and DNS/VPN index paths while keeping unlisted hosts open.
    std::fs::write(
        list_path(&dir, "anime-sites.idx"),
        lockin_netcore::encode_hosts(&["miruro.cx".to_owned(), "miruro.to".to_owned()]),
    )
    .expect("stale idx");
    note_site_list_dir(dir.to_string_lossy().into_owned());

    let mut bundle = load_bundle(&dir).expect("bundle");
    bundle.web = Some(WebConfig {
        read_webview_urls: true,
        ..WebConfig::default()
    });
    bundle
        .extensions
        .push(installed_list("lock-in.extension.list.anime-sites"));
    bundle
        .extensions
        .push(walk_companion("lockin.user.browser.firefox", true));
    let flow = crate::flows::selector_flow(
        "anime",
        "Anime Sites",
        "lock-in.extension.list.anime-sites",
        LIST_KIND,
        "anime-sites",
        "Anime sites are blocked.",
        "detail",
    );
    bundle.flows.push(flow);
    let ctx = EvalContext::default();

    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "miruro.tv").len(),
        1
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "www.miruro.tv").len(),
        1
    );
    assert_eq!(
        browser_page_list_refs(&dir, &bundle, &ctx, "miruro.to").len(),
        1
    );
    assert!(browser_page_list_refs(&dir, &bundle, &ctx, "example.com").is_empty());
    assert!(browser_page_list_refs(&dir, &bundle, &ctx, "notmiruro.tv").is_empty());

    let nodes = [WindowHost {
        class_name: "android.webkit.WebView",
        text: "https://miruro.tv/home",
        content_desc: "",
        view_id: "",
    }];
    assert_eq!(webview_list_refs(&bundle, &ctx, &nodes).len(), 1);

    let indexes = blocking_indexes(&bundle, &ctx);
    assert_eq!(indexes.len(), 1);
    assert!(indexes[0].0.contains("miruro.tv"));
    assert!(indexes[0].0.contains("www.miruro.tv"));
    assert!(indexes[0].0.contains("miruro.to"));
    assert!(!indexes[0].0.contains("example.com"));
    assert!(!indexes[0].0.contains("notmiruro.tv"));

    let _ = std::fs::remove_dir_all(&dir);
}
