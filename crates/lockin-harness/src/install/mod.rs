//! Host install-gate cases run by `just harness check`. No device.
//!
//! The gate still only labels a registration. `evaluate` reads `PolicyBundle.browsers`
//! and blocks a `FALLBACK` browser when screen watch is down, and when the active
//! level sets `fallback_requires_full_vpn` and the mode is not full VPN.
//! Each case injects flows for `browser_extension` / `missing`, the site host, and
//! `org.mozilla.firefox`, then decides the selectors `InstallGate` would attach.
//! The catalog is `catalog/browsers.json`. A repeat install while the extension is
//! still missing returns another tamper record. After `BrowserWelcome` it does not.
//!
//! `install-on-device` is a browser-like app the catalog does not know. It is gated
//! the same way until `BrowserWelcome`. `install-user-tighten` and
//! `install-user-loosen` edit one install flow under `user_label_needs_buddy`.
//! `install-buddy` keeps one install blocked until a buddy approval for that flow.
//! The user cannot open it, and the in-app decision carries an empty signature.

mod buddy;
mod cases;
mod gate;

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use lockin_policy::CompiledBundle;
use lockin_proto::browser::v1::{BrowserCatalog, BrowserEntry, ExtensionSupport};
use lockin_proto::commitment::v1::{
    Commitment, CommitmentLevel, NetworkProtections, Protections, Sensor, SensorOutage,
};
use lockin_proto::extension::v1::{
    ExtensionManifest, InstalledExtension, SelectorMatch, SelectorRef, SelectorSpec,
};
use lockin_proto::network::v1::{NetworkMode, NetworkPolicy};
use lockin_proto::policy::v1::{Decision, EvalContext, Event, Flow, HitSource, SelectorHit, event};
use lockin_proto::sync::v1::PolicyBundle;
use serde::Deserialize;

use crate::model::Vector;

const APPS: &str = "lockin.builtin.apps";
const WEB: &str = "lockin.builtin.web";
const TAMPER_KIND: &str = "TAMPER_KIND_BROWSER_EXTENSION_MISSING";

const HOST_IDS: &[&str] = &[
    "install-catalog",
    "browser-no-extension",
    "browser-fallback",
    "pwa-install",
    "install-on-device",
    "install-user-tighten",
    "install-user-loosen",
    "install-buddy",
];

// Covered in harness/vectors.toml. install-on-device, install-user-tighten, and
// install-user-loosen run here and are host ids. That file does not list them yet.
const REGISTERED_IDS: &[&str] = &[
    "install-catalog",
    "browser-no-extension",
    "browser-fallback",
    "pwa-install",
];

struct InstallLine {
    id: &'static str,
    ok: bool,
    detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Support {
    None,
    Full,
    Curated,
    Other,
}

#[derive(Clone)]
struct Browser {
    support: Support,
}

struct Catalog {
    by_app: HashMap<String, Browser>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateStatus {
    Unregistered,
    InstallPending,
    Connected,
    Fallback,
}

struct Registration {
    status: GateStatus,
    version: String,
    heartbeat: i64,
}

struct Probe {
    catalog: Catalog,
    bundle: PolicyBundle,
    compiled: CompiledBundle,
    registrations: HashMap<String, Registration>,
    seq: i64,
    screen_watch_down: bool,
    /// A user label that loosens an install flow waits for a grant when this is set.
    user_label_needs_buddy: bool,
    buddy_held: Vec<String>,
    buddy_grants: Vec<InstallGrant>,
}

struct InstallGrant {
    flow_id: String,
    starts_at_unix_ms: i64,
    ends_at_unix_ms: i64,
}

struct InstalledApp<'a> {
    app_id: &'a str,
    at: i64,
    browser_like: bool,
    host: &'a str,
}

struct Hit {
    decision: Decision,
    flow: String,
    selectors: Vec<String>,
    tamper_id: String,
    status: String,
    log_seq: i64,
    log_kind: String,
    headline: String,
}

struct Expect<'a> {
    decision: Decision,
    flow: &'a str,
    selectors: &'a [String],
    tamper_id: &'a str,
    status: &'a str,
    log_seq: i64,
}

#[derive(Deserialize)]
struct CatalogFile {
    entries: Vec<CatalogEntry>,
}

#[derive(Deserialize)]
struct CatalogEntry {
    #[serde(default, rename = "appIds")]
    app_ids: Vec<String>,
    #[serde(default)]
    support: String,
}

/// Runs the host install cases. True when a verdict or tamper record is wrong.
#[must_use]
pub(crate) fn install_failed(root: &Path) -> bool {
    println!("install");
    let catalog = match load_catalog(&root.join("catalog/browsers.json")) {
        Ok(catalog) => catalog,
        Err(err) => {
            println!("  catalog {err}");
            return true;
        }
    };
    let ran = rows(&catalog);
    let drifted =
        ran.len() != HOST_IDS.len() || ran.iter().zip(HOST_IDS).any(|(row, id)| row.id != *id);
    if drifted {
        println!("  case ids do not match the host id list");
    }
    let mut failed = drifted;
    for row in &ran {
        let state = if row.ok { "ok" } else { "mismatch" };
        if !row.ok {
            failed = true;
        }
        println!("  {:<22} {state}", row.id);
        if !row.ok {
            for line in row.detail.lines() {
                println!("    {line}");
            }
        }
    }
    failed
}

/// True when `id` is a host install case. It does not need a separate device class.
#[must_use]
pub(crate) fn is_host_id(id: &str) -> bool {
    HOST_IDS.contains(&id)
}

/// Covered vectors for the host cases.
#[must_use]
pub(crate) fn registry_problems(vectors: &[Vector]) -> Vec<String> {
    REGISTERED_IDS
        .iter()
        .filter_map(|id| vector_problem(vectors, id))
        .collect()
}

fn vector_problem(vectors: &[Vector], id: &str) -> Option<String> {
    let Some(vector) = vectors.iter().find(|vector| vector.id == id) else {
        return Some(format!("install host case {id} has no vector"));
    };
    let listed = vector.scenarios.iter().any(|scenario| scenario == id);
    if vector.status == "covered" && listed {
        None
    } else {
        Some(format!(
            "vector {id} is not a covered host install scenario"
        ))
    }
}

fn rows(catalog: &Catalog) -> Vec<InstallLine> {
    vec![
        cases::install_catalog(catalog),
        cases::browser_no_extension(catalog),
        cases::browser_fallback(catalog),
        cases::pwa_install(catalog),
        gate::install_on_device(catalog),
        gate::install_user_tighten(catalog),
        gate::install_user_loosen(catalog),
        buddy::install_buddy(catalog),
    ]
}

fn load_catalog(path: &Path) -> Result<Catalog, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let file: CatalogFile =
        serde_json::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
    let mut by_app = HashMap::new();
    for entry in file.entries {
        let browser = Browser {
            support: parse_support(&entry.support),
        };
        for app_id in entry.app_ids {
            if app_id.is_empty() {
                continue;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = by_app.entry(app_id) {
                slot.insert(browser.clone());
            }
        }
    }
    Ok(Catalog { by_app })
}

fn parse_support(raw: &str) -> Support {
    match raw {
        "EXTENSION_SUPPORT_NONE" => Support::None,
        "EXTENSION_SUPPORT_FULL" => Support::Full,
        "EXTENSION_SUPPORT_CURATED" => Support::Curated,
        _ => Support::Other,
    }
}

fn open_probe(catalog: &Catalog) -> Probe {
    let mut bundle = probe_bundle();
    bundle.browsers = Some(browsers_proto(catalog));
    Probe {
        catalog: Catalog {
            by_app: catalog.by_app.clone(),
        },
        compiled: CompiledBundle::compile(bundle.clone()),
        bundle,
        registrations: HashMap::new(),
        seq: 0,
        screen_watch_down: false,
        user_label_needs_buddy: true,
        buddy_held: Vec::new(),
        buddy_grants: Vec::new(),
    }
}

fn browsers_proto(catalog: &Catalog) -> BrowserCatalog {
    let mut entries: Vec<BrowserEntry> = catalog
        .by_app
        .iter()
        .map(|(app_id, browser)| BrowserEntry {
            app_ids: vec![app_id.clone()],
            support: i32::from(match browser.support {
                Support::None => ExtensionSupport::None,
                Support::Full => ExtensionSupport::Full,
                Support::Curated => ExtensionSupport::Curated,
                Support::Other => ExtensionSupport::Unspecified,
            }),
            ..BrowserEntry::default()
        })
        .collect();
    entries.sort_by(|left, right| left.app_ids.cmp(&right.app_ids));
    BrowserCatalog {
        entries,
        ..BrowserCatalog::default()
    }
}

fn probe_bundle() -> PolicyBundle {
    PolicyBundle {
        revision: 1,
        flows: vec![
            block_flow("browser-extension", APPS, "browser_extension", "missing"),
            block_flow("reddit", WEB, "host", "reddit.com"),
            block_flow("firefox-app", APPS, "app", cases::FIREFOX),
        ],
        extensions: vec![
            installed(APPS, "app", SelectorMatch::Exact),
            installed(WEB, "host", SelectorMatch::DomainSuffix),
        ],
        ..PolicyBundle::default()
    }
}

fn block_flow(id: &str, extension_id: &str, kind: &str, key: &str) -> Flow {
    Flow {
        id: id.to_owned(),
        enabled: true,
        selects: vec![selector(extension_id, kind, key)],
        ..Flow::default()
    }
}

fn installed(id: &str, kind: &str, style: SelectorMatch) -> InstalledExtension {
    InstalledExtension {
        enabled: true,
        manifest: Some(ExtensionManifest {
            id: id.to_owned(),
            selectors: vec![SelectorSpec {
                kind: kind.to_owned(),
                r#match: i32::from(style),
                ..SelectorSpec::default()
            }],
            ..ExtensionManifest::default()
        }),
        ..InstalledExtension::default()
    }
}

fn selector(extension_id: &str, kind: &str, key: &str) -> SelectorRef {
    SelectorRef {
        extension_id: extension_id.to_owned(),
        kind: kind.to_owned(),
        key: key.to_owned(),
        ..SelectorRef::default()
    }
}

impl Probe {
    fn app_is_held(&self, app_id: &str) -> bool {
        if app_id.is_empty() {
            return false;
        }
        self.buddy_held.iter().any(|flow_id| {
            self.bundle.flows.iter().any(|flow| {
                flow.id == *flow_id
                    && flow.enabled
                    && flow
                        .selects
                        .iter()
                        .any(|selector| selector.kind == "app" && selector.key == app_id)
            })
        })
    }

    fn buddy_grant_open(&self, flow_id: &str, at: i64) -> bool {
        self.buddy_grants.iter().any(|grant| {
            grant.flow_id == flow_id && at >= grant.starts_at_unix_ms && at < grant.ends_at_unix_ms
        })
    }

    fn configure(&mut self, mode: NetworkMode, require_full_vpn: bool, screen_watch_down: bool) {
        self.screen_watch_down = screen_watch_down;
        self.bundle.network = Some(NetworkPolicy {
            mode: i32::from(mode),
            ..NetworkPolicy::default()
        });
        self.bundle.commitment = Some(Commitment {
            active_level_id: "day".into(),
            levels: vec![CommitmentLevel {
                id: "day".into(),
                protections: Some(Protections {
                    network: Some(NetworkProtections {
                        fallback_requires_full_vpn: require_full_vpn,
                        ..NetworkProtections::default()
                    }),
                    ..Protections::default()
                }),
                ..CommitmentLevel::default()
            }],
            ..Commitment::default()
        });
        self.compiled = CompiledBundle::compile(self.bundle.clone());
    }

    fn on_install(&mut self, app: &InstalledApp<'_>) -> Option<Hit> {
        self.decide(app, true)
    }

    fn on_hello(&mut self, app_id: &str, version: &str, at: i64) -> Option<Hit> {
        if app_id.is_empty() {
            return None;
        }
        self.registrations.insert(
            app_id.to_owned(),
            Registration {
                status: GateStatus::Connected,
                version: version.to_owned(),
                heartbeat: at,
            },
        );
        self.decide(
            &InstalledApp {
                app_id,
                at,
                browser_like: true,
                host: "",
            },
            false,
        )
    }

    fn decide(&mut self, app: &InstalledApp<'_>, from_install: bool) -> Option<Hit> {
        let host = site_host(app.host);
        let entry = if app.app_id.is_empty() {
            None
        } else {
            self.catalog.by_app.get(app.app_id)
        };
        if entry.is_none() && !app.browser_like && host.is_empty() && !self.app_is_held(app.app_id)
        {
            return None;
        }
        let prior = if app.app_id.is_empty() {
            None
        } else {
            self.registrations.get(app.app_id)
        };
        let connected = prior.is_some_and(|reg| reg.status == GateStatus::Connected);
        let support = entry.map(|browser| browser.support);
        let missing = extension_missing(support, app.browser_like, connected);
        let known = entry.is_some();
        let (version, heartbeat) = match prior {
            Some(reg) => (
                reg.version.clone(),
                if connected { reg.heartbeat } else { 0 },
            ),
            None => (String::new(), 0),
        };
        let status = registration_status(support, known, app.browser_like, connected);
        if let Some(chosen) = status
            && !app.app_id.is_empty()
        {
            self.registrations.insert(
                app.app_id.to_owned(),
                Registration {
                    status: chosen,
                    version,
                    heartbeat,
                },
            );
        }
        let tamper_id = if from_install && missing {
            format!("browser-extension-missing:{}:{}", app.app_id, app.at)
        } else {
            String::new()
        };
        let selectors = hit_selectors(app.app_id, &host, missing);
        let event = Event {
            at_unix_ms: app.at,
            kind: Some(event::Kind::Hit(SelectorHit {
                selectors: selectors.iter().map(|key| parse_selector(key)).collect(),
                app_id: app.app_id.to_owned(),
                source: i32::from(HitSource::Install),
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let mut ctx = EvalContext::default();
        if self.screen_watch_down {
            ctx.sensor_outages.push(SensorOutage {
                sensor: Sensor::ScreenWatch.into(),
                ..SensorOutage::default()
            });
        }
        let verdict = self.compiled.evaluate(&ctx, &event);
        let (log_seq, log_kind) = if tamper_id.is_empty() {
            (0, String::new())
        } else {
            self.seq += 1;
            (self.seq, TAMPER_KIND.to_owned())
        };
        let mut decision = verdict.decision();
        let mut flow = verdict.flow_id;
        if decision == Decision::Block && self.buddy_grant_open(&flow, app.at) {
            decision = Decision::Allow;
            flow.clear();
        }
        Some(Hit {
            decision,
            flow,
            selectors,
            tamper_id,
            status: status.map_or_default(status_name).to_owned(),
            log_seq,
            log_kind,
            headline: verdict
                .explanation
                .as_ref()
                .map_or(String::new(), |explanation| explanation.headline.clone()),
        })
    }
}

fn extension_missing(support: Option<Support>, browser_like: bool, connected: bool) -> bool {
    if connected {
        return false;
    }
    if support == Some(Support::None) {
        return false;
    }
    if support.is_some_and(supports_extensions) {
        return true;
    }
    browser_like
}

fn supports_extensions(support: Support) -> bool {
    matches!(support, Support::Full | Support::Curated)
}

fn registration_status(
    support: Option<Support>,
    known: bool,
    browser_like: bool,
    connected: bool,
) -> Option<GateStatus> {
    if !known && !browser_like {
        return None;
    }
    if connected {
        return Some(GateStatus::Connected);
    }
    if support == Some(Support::None) {
        return Some(GateStatus::Fallback);
    }
    if support.is_some_and(supports_extensions) {
        return Some(GateStatus::InstallPending);
    }
    Some(GateStatus::Unregistered)
}

const fn status_name(status: GateStatus) -> &'static str {
    match status {
        GateStatus::Unregistered => "BROWSER_STATUS_UNREGISTERED",
        GateStatus::InstallPending => "BROWSER_STATUS_INSTALL_PENDING",
        GateStatus::Connected => "BROWSER_STATUS_CONNECTED",
        GateStatus::Fallback => "BROWSER_STATUS_FALLBACK",
    }
}

fn hit_selectors(app_id: &str, host: &str, missing: bool) -> Vec<String> {
    let mut selectors = Vec::new();
    if !app_id.is_empty() {
        selectors.push(format!("{APPS}/app/{app_id}"));
    }
    if !host.is_empty() {
        selectors.push(format!("{WEB}/host/{host}"));
    }
    if missing {
        selectors.push(format!("{APPS}/browser_extension/missing"));
    }
    selectors
}

fn parse_selector(key: &str) -> SelectorRef {
    let mut parts = key.splitn(3, '/');
    let extension_id = parts.next().unwrap_or_default();
    let kind = parts.next().unwrap_or_default();
    let value = parts.next().unwrap_or_default();
    selector(extension_id, kind, value)
}

fn site_host(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let after_scheme = trimmed.split_once("://").map_or(trimmed, |(_, rest)| rest);
    let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    authority
        .split_once(':')
        .map_or(authority, |(host, _)| host)
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

fn line(id: &'static str, misses: &[String]) -> InstallLine {
    InstallLine {
        id,
        ok: misses.is_empty(),
        detail: misses.join("\n"),
    }
}

fn expect(hit: Option<&Hit>, label: &str, want: &Expect) -> Vec<String> {
    let Some(hit) = hit else {
        return vec![format!("{label}: install produced no hit")];
    };
    let mut gaps = Vec::new();
    if hit.decision != want.decision || hit.flow != want.flow {
        gaps.push(format!(
            "{label}: decision {} flow {}, expected {} flow {}",
            decision_name(hit.decision),
            shown(&hit.flow),
            decision_name(want.decision),
            shown(want.flow),
        ));
    }
    if hit.selectors.as_slice() != want.selectors {
        gaps.push(format!(
            "{label}: selectors [{}], expected [{}]",
            hit.selectors.join("|"),
            want.selectors.join("|"),
        ));
    }
    if hit.tamper_id != want.tamper_id {
        gaps.push(format!(
            "{label}: tamper {}, expected {}",
            shown(&hit.tamper_id),
            shown(want.tamper_id),
        ));
    }
    if hit.status != want.status {
        gaps.push(format!(
            "{label}: status {}, expected {}",
            shown(&hit.status),
            shown(want.status),
        ));
    }
    if want.tamper_id.is_empty() {
        if hit.log_seq != 0 || !hit.log_kind.is_empty() {
            gaps.push(format!("{label}: wrote a tamper log entry"));
        }
    } else if hit.log_kind != TAMPER_KIND || hit.log_seq != want.log_seq {
        gaps.push(format!(
            "{label}: log {} seq {}, expected {TAMPER_KIND} seq {}",
            shown(&hit.log_kind),
            hit.log_seq,
            want.log_seq,
        ));
    }
    gaps
}

fn decision_name(decision: Decision) -> &'static str {
    match decision {
        Decision::Allow => "allow",
        Decision::Warn => "warn",
        Decision::Friction => "friction",
        Decision::Block => "block",
        Decision::Unspecified => "unspecified",
    }
}

fn shown(value: &str) -> &str {
    if value.is_empty() { "-" } else { value }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{HOST_IDS, load_catalog, rows, site_host};

    #[test]
    fn host_install_cases_match() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let catalog = load_catalog(&root.join("catalog/browsers.json")).expect("catalog");
        let ran = rows(&catalog);
        assert_eq!(ran.iter().map(|row| row.id).collect::<Vec<_>>(), HOST_IDS);
        let failed: Vec<_> = ran
            .iter()
            .filter(|row| !row.ok)
            .map(|row| format!("{}: {}", row.id, row.detail))
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }

    #[test]
    fn site_host_strips_the_url() {
        assert_eq!(
            site_host("HTTPS://user:pass@Old.Reddit.com:443/r/pics?x=1"),
            "old.reddit.com"
        );
    }
}
