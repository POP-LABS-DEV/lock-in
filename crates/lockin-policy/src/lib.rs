//! Flow evaluation. Pure: no IO, no clock, no platform calls.
//! Every platform event source feeds this one owner.
#![allow(
    dead_code,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::needless_update,
    clippy::items_after_statements,
    clippy::assigning_clones,
    clippy::unnecessary_wraps
)]

mod active;
mod adult_screen;
mod alarm;
mod alarm_from_rule;
mod barrier;
mod barrier_buddy;
mod barrier_force;
mod browsers;
mod commitment;
mod compiled;
mod decommission;
mod detect;
mod edit;
mod edit_gate;
mod edit_keywords;
mod fallback;
mod flow_compile;
pub mod flow_dsl;
mod gate;
mod ladder;
mod level_edit;
mod link;
mod moment;
mod night;
mod overlay;
mod pause;
mod private_tab;
mod profile;
mod reflect;
mod script;
mod select;
mod sensor_targets;
mod sensors;
mod simulate;
mod transition;
mod unknown_browser;
mod usage;
mod web_select;

pub use active::active_blocks;
pub use adult_screen::{
    FREEPIK_HIGH_LINE, FREEPIK_HIGH_STRONG_LINE, FREEPIK_MED_HIGH_LINE, FreepikParts,
    MARQO_DRAWN_LINE, MARQO_ESCALATE_LINE, MARQO_LINE, ModernReason, modern_hides_at,
    modern_reason_at,
};
pub use alarm::{
    condition_met, decide, disarm, episode_may_restart, next_alarm_opening,
    next_stop_clear_unix_ms, quiet_match, require_unmet,
};
pub use alarm_from_rule::plans_from_rules;
pub use barrier::{
    BarrierStatus, PathAttempt, SecretAttempt, UnlockProgress, evaluate_barrier, restart_wait,
};
pub use barrier_buddy::{BuddyApproval, eval_buddy};
pub use barrier_force::{StackInForce, stack_in_force};
pub use commitment::{
    CommitmentError, complete_lower, raise, request_lower, request_lower_after, stacked_route_delay,
};
pub use compiled::CompiledBundle;
pub use decommission::{
    DecommissionError, DecommissionStep, cancel_decommission, complete_decommission,
    request_decommission,
};
pub use detect::{
    FrameFate, FrameVerdict, FrameWatch, NoText, PictureScore, ScreenCategory, SettledFrame,
    TextRecognizer, TextScore, cascade, category_bundle,
};
pub use edit::{
    Classified, DISMISSED_OPEN_APPS, OpenAppChange, OpenAppDecision, PendingDraft, USER_OPEN_APPS,
    apply_alarm_op, apply_android_op, apply_flow_op, apply_linux_op, apply_macos_op,
    apply_network_op, apply_night_op, apply_protections_op, classify_alarm, classify_alarm_delete,
    classify_alarms, classify_android, classify_flow, classify_flow_delete,
    classify_flow_with_categories, classify_linux, classify_macos, classify_network,
    classify_night, classify_night_delete, classify_open_app, invalid_flow_line_change, kind_label,
    pending_allowed_hosts, pending_app_overwrite_off, pending_browser_forget,
    pending_browser_vpn_extensions_off, pending_buddy_browsing_off, pending_buddy_unlink,
    pending_bundle_restore, pending_extension_remove, pending_list_allows,
    pending_require_extension_off, pending_upstream_change, pending_vpn_force_slot_off,
    pending_vpn_stop,
};
pub use edit_keywords::merge_keyword_selects;
pub use flow_compile::{CompileInput, compile_policy};
pub use gate::ContinuousUse;
pub use ladder::{local_day_at, next_day_start_unix_ms};
pub use level_edit::{
    DEFAULT_DECOMMISSION_DELAY_MINUTES, LevelEditError, delete_level, insert_level, rename_level,
    reorder_levels,
};
pub use link::{LinkAction, LinkHandoff, handoff, private_tab_choice};
pub use moment::block_moment;
pub use night::{compile_nights, effective_night_plan, night_occurrence, wind_down_delay_ms};
pub use overlay::overlay_text;
pub use pause::write_pause;
pub use private_tab::{
    FIREFOX_PRIVATE_EXTRA, PrivateBrowsingExtra, PrivateTabLimit, PrivateTabOutcome,
    linux_private_tab_argv, private_tab,
};
pub use profile::schedule_auto_off;
pub use reflect::write_reflect;
pub use script::*;
pub use select::DETECT_EXTENSION_ID;
pub use simulate::simulate;
pub use transition::{Snapshot, next_static_wake, transition};
pub use unknown_browser::{
    BrowserClass, BrowserSignals, CatalogHit, SCREEN_SITES, TRAFFIC_SITES, address_matches,
    classify_browser, count_sites, host_site, registrable_domain,
};
pub use usage::{
    ActivitySource, SampleAt, UsageWarning, fold_counters, is_visible_usage_app, quota_warnings,
    rebuild_activity,
};

use std::borrow::Cow;

use lockin_proto::builtin::v1::AppListDefinition;
use lockin_proto::commitment::v1::grant_scope;
use lockin_proto::common::v1::device_scope;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Explanation, Flow, Lockout, ResponseStep,
    SelectorHit, Verdict, event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use compiled::FlowIndex;
use gate::{Gates, profile_active};
use select::{hit_selectors, screen_content_ready};

const MINUTE_MS: i64 = 60_000;
const APPS_EXTENSION: &str = "lockin.builtin.apps";

fn curated_list(
    id: &str,
    title: &str,
    auto_category_ids: &[&str],
    app_ids: &[&str],
    linux_app_ids: &[&str],
    web_hosts: &[&str],
    auto_match: bool,
) -> AppListDefinition {
    AppListDefinition {
        id: id.to_owned(),
        title: title.to_owned(),
        description: String::new(),
        builtin: true,
        app_ids: app_ids.iter().map(|s| (*s).to_owned()).collect(),
        excluded_app_ids: Vec::new(),
        auto_category_ids: auto_category_ids.iter().map(|s| (*s).to_owned()).collect(),
        auto_match_enabled: auto_match,
        linux_app_ids: linux_app_ids.iter().map(|s| (*s).to_owned()).collect(),
        excluded_linux_app_ids: Vec::new(),
        web_hosts: web_hosts.iter().map(|s| (*s).to_owned()).collect(),
        excluded_web_hosts: Vec::new(),
    }
}

/// Built-in curated app lists available on every bundle across Android, Linux, and Web.
#[must_use]
pub fn default_curated_app_lists() -> Vec<AppListDefinition> {
    let mut lists = vec![
        curated_list(
            "social",
            "Social Media",
            &[],
            &[
                "com.instagram.android",
                "com.instagram.lite",
                "com.instagram.barcelona",
                "com.facebook.katana",
                "com.facebook.lite",
                "com.twitter.android",
                "com.snapchat.android",
                "com.reddit.frontpage",
                "com.pinterest",
                "com.tumblr",
                "com.linkedin.android",
                "org.joinmastodon.android",
                "xyz.blueskyweb.app",
                "com.bereal.ft",
                "com.bd.nproject",
                "com.zhiliaoapp.musically",
                "com.zhiliaoapp.musically.go",
                "com.ss.android.ugc.trill",
            ],
            &["tuba", "dev.geopjr.Tuba", "tokodon", "org.kde.tokodon"],
            &[
                "instagram.com",
                "threads.net",
                "tiktok.com",
                "x.com",
                "twitter.com",
                "facebook.com",
                "snapchat.com",
                "reddit.com",
                "pinterest.com",
                "tumblr.com",
                "linkedin.com",
                "bsky.app",
                "bere.al",
            ],
            false,
        ),
        curated_list(
            "games",
            "Games",
            &["games"],
            &[
                "com.roblox.client",
                "com.mojang.minecraftpe",
                "com.epicgames.fortnite",
                "com.supercell.clashofclans",
                "com.supercell.clashroyale",
                "com.supercell.brawlstars",
                "com.tencent.ig",
                "com.activision.callofduty.shooter",
                "com.dts.freefireth",
                "com.innersloth.spacemafia",
                "com.king.candycrushsaga",
                "com.kiloo.subwaysurf",
                "com.miHoYo.GenshinImpact",
                "com.nianticlabs.pokemongo",
                "jp.pokemon.pokemontcgp",
                "com.scopely.monopolygo",
                "com.dreamgames.royalmatch",
                "com.kitkagames.fallbuddies",
                "com.mobile.legends",
                "com.fiogonia.blocks",
                "com.miniclip.eightballpool",
                "air.com.lunime.gachalife",
                "com.valvesoftware.android.steam.community",
            ],
            &[
                "steam",
                "com.valvesoftware.Steam",
                "lutris",
                "net.lutris.Lutris",
                "heroic",
                "com.heroicgameslauncher.hgl",
                "prismlauncher",
                "org.prismlauncher.PrismLauncher",
                "retroarch",
                "org.libretro.RetroArch",
                "bottles",
                "com.usebottles.bottles",
            ],
            &[
                "store.steampowered.com",
                "steamcommunity.com",
                "roblox.com",
                "itch.io",
                "chess.com",
                "lichess.org",
            ],
            true,
        ),
        curated_list(
            "shortform-video",
            "Shortform & Video",
            &[],
            &[
                "com.google.android.youtube",
                "com.google.android.apps.youtube.kids",
                "com.zhiliaoapp.musically",
                "com.zhiliaoapp.musically.go",
                "com.ss.android.ugc.trill",
                "tv.twitch.android.app",
                "com.kick.mobile",
                "com.netflix.mediaclient",
                "com.disney.disneyplus",
                "com.hulu.plus",
                "com.amazon.avod.thirdpartyclient",
                "com.wbd.stream",
                "com.peacocktv.peacockandroid",
                "com.cbs.app",
                "com.crunchyroll.crunchyroid",
            ],
            &[
                "freetube",
                "io.freetubeapp.FreeTube",
                "vacuumtube",
                "chatterino",
                "com.chatterino.chatterino",
                "stremio",
                "com.stremio.Stremio",
            ],
            &[
                "youtube.com",
                "youtu.be",
                "tiktok.com",
                "twitch.tv",
                "kick.com",
                "netflix.com",
                "disneyplus.com",
                "hulu.com",
                "primevideo.com",
                "max.com",
                "peacocktv.com",
                "paramountplus.com",
                "crunchyroll.com",
                "rumble.com",
            ],
            false,
        ),
        curated_list(
            "messaging",
            "Messaging",
            &[],
            &[
                "com.discord",
                "org.telegram.messenger",
                "com.whatsapp",
                "com.whatsapp.w4b",
                "org.thoughtcrime.securesms",
                "com.facebook.orca",
                "com.facebook.talk",
                "com.Slack",
                "com.tencent.mm",
                "jp.naver.line.android",
                "kik.android",
                "com.viber.voip",
                "com.groupme.android",
                "com.microsoft.teams",
            ],
            &[
                "discord",
                "com.discordapp.Discord",
                "vesktop",
                "dev.vencord.Vesktop",
                "webcord",
                "armcord",
                "telegram-desktop",
                "org.telegram.desktop",
                "signal-desktop",
                "org.signal.Signal",
                "slack",
                "com.slack.Slack",
                "element-desktop",
                "im.riot.Riot",
                "whatsapp-for-linux",
            ],
            &[
                "discord.com",
                "discordapp.com",
                "web.telegram.org",
                "web.whatsapp.com",
                "slack.com",
                "messenger.com",
            ],
            false,
        ),
        curated_list(
            "shopping",
            "Shopping",
            &[],
            &[
                "com.amazon.mShop.android.shopping",
                "com.ebay.mobile",
                "com.einnovation.temu",
                "com.zzkko",
                "com.alibaba.aliexpresshd",
                "com.contextlogic.wish",
            ],
            &[],
            &[
                "amazon.com",
                "amazon.ca",
                "ebay.com",
                "temu.com",
                "shein.com",
                "aliexpress.com",
                "wish.com",
            ],
            false,
        ),
        curated_list("browsers", "Browsers", &[], &[], &[], &[], false),
        curated_list(
            "dating",
            "Dating",
            &[],
            &[
                "com.tinder",
                "com.bumble.app",
                "co.hinge.app",
                "com.grindrapp.android",
                "com.badoo.mobile",
                "com.okcupid.okcupid",
                "com.pof.android",
                "com.affinityapps.blk",
                "com.affinityapps.chispa",
                "com.azarlive.android",
                "com.myyearbook.m",
                "co.yellw.yellowapp",
                "com.dazz.hoop",
            ],
            &[],
            &[
                "tinder.com",
                "bumble.com",
                "hinge.co",
                "okcupid.com",
                "grindr.com",
                "badoo.com",
                "pof.com",
            ],
            false,
        ),
        curated_list(
            "gambling",
            "Gambling",
            &[],
            &[
                "com.draftkings.sportsbook",
                "com.fanduel.sportsbook",
                "com.playmgm.nj.sports",
                "com.bet365Wrapper.Bet365_Application",
                "com.hardrockdigital.client",
                "com.kalshi.mobile",
                "com.polymarket.android",
            ],
            &[],
            &[
                "draftkings.com",
                "fanduel.com",
                "bet365.com",
                "hardrock.bet",
                "kalshi.com",
                "polymarket.com",
            ],
            false,
        ),
    ];
    if let Some(browsers) = lists.iter_mut().find(|list| list.id == "browsers") {
        browsers.app_ids = crate::browsers::android_browser_ids().to_vec();
        browsers.linux_app_ids = crate::browsers::linux_browser_ids().to_vec();
    }
    lists
}

/// App lists configured on `bundle`, plus any missing built-in curated lists.
#[must_use]
pub fn app_lists_for(bundle: &PolicyBundle) -> Vec<AppListDefinition> {
    let mut lists = bundle
        .apps
        .as_ref()
        .map_or_default(|apps| apps.app_lists.clone());
    for curated in default_curated_app_lists() {
        if let Some(existing) = lists.iter_mut().find(|existing| existing.id == curated.id) {
            if existing.builtin {
                refresh_builtin(existing, &curated);
            }
        } else {
            lists.push(curated);
        }
    }
    lists
}

/// Named packages from the current curated list join a saved builtin list.
///
/// A list whose curated copy does not auto-match stays that way, so a stored
/// Social Media list cannot keep pulling in Android's social bucket.
fn refresh_builtin(existing: &mut AppListDefinition, curated: &AppListDefinition) {
    if !curated.auto_match_enabled {
        existing.auto_match_enabled = false;
        existing.auto_category_ids.clear();
    }
    for id in &curated.app_ids {
        if !existing.app_ids.iter().any(|have| have == id)
            && !existing.excluded_app_ids.iter().any(|have| have == id)
        {
            existing.app_ids.push(id.clone());
        }
    }
    for id in &curated.linux_app_ids {
        if !existing
            .linux_app_ids
            .iter()
            .any(|have| have.eq_ignore_ascii_case(id))
            && !existing
                .excluded_linux_app_ids
                .iter()
                .any(|have| have.eq_ignore_ascii_case(id))
        {
            existing.linux_app_ids.push(id.clone());
        }
    }
    for host in &curated.web_hosts {
        if !existing.web_hosts.iter().any(|have| have == host)
            && !existing.excluded_web_hosts.iter().any(|have| have == host)
        {
            existing.web_hosts.push(host.clone());
        }
    }
}

/// Packages Android labels `CATEGORY_SOCIAL` that are not social feeds.
/// SMS, chat, and the Contacts/Phone address book would otherwise join Social
/// Media whenever that list auto-matches.
const NOT_SOCIAL: &[&str] = &[
    "com.google.android.apps.messaging",
    "com.samsung.android.messaging",
    "com.android.mms",
    "com.google.android.contacts",
    "com.android.contacts",
    "com.google.android.dialer",
    "com.android.dialer",
    "com.discord",
    "com.whatsapp",
    "com.whatsapp.w4b",
    "org.telegram.messenger",
    "org.thoughtcrime.securesms",
    "com.facebook.orca",
    "com.Slack",
    "com.viber.voip",
    "jp.naver.line.android",
    "com.microsoft.teams",
    "us.zoom.videomeetings",
    "com.google.android.apps.dynamite",
];

fn skips_social_auto(app_id: &str) -> bool {
    NOT_SOCIAL.contains(&app_id)
}

fn category_auto_matches(list: &AppListDefinition, app_id: &str, categories: &[&str]) -> bool {
    if !list.auto_match_enabled || (list.id == "social" && skips_social_auto(app_id)) {
        return false;
    }
    categories
        .iter()
        .any(|category| list.auto_category_ids.iter().any(|id| id == category))
}

/// App list IDs matching `app_id`, using `AppCatalog` categories and `extra_categories`.
///
/// A package named on the list still matches after an exclusion check. Category
/// auto-match does not put SMS or chat apps on Social Media. An explicit entry in
/// `app_ids` still does, and an exclusion still wins over both.
#[must_use]
pub fn matching_app_list_ids(
    bundle: &PolicyBundle,
    app_id: &str,
    extra_categories: &[String],
) -> Vec<String> {
    if app_id.is_empty() {
        return Vec::new();
    }
    let mut categories: Vec<&str> = extra_categories
        .iter()
        .map(String::as_str)
        .filter(|id| !id.is_empty())
        .collect();
    if let Some(catalog) = bundle.app_catalog.as_ref()
        && let Some(entry) = catalog.entries.iter().find(|entry| entry.app_id == app_id)
    {
        for cat in &entry.category_ids {
            if !cat.is_empty() && !categories.contains(&cat.as_str()) {
                categories.push(cat.as_str());
            }
        }
    }
    app_lists_for(bundle)
        .into_iter()
        .filter(|list| {
            let excluded = list.excluded_app_ids.iter().any(|id| id == app_id)
                || list
                    .excluded_linux_app_ids
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(app_id));
            if excluded {
                return false;
            }
            list.app_ids.iter().any(|id| id == app_id)
                || list
                    .linux_app_ids
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(app_id))
                || (list.id == "browsers" && crate::browsers::is_catalog_browser(app_id))
                || category_auto_matches(list, app_id, &categories)
        })
        .map(|list| list.id)
        .collect()
}

/// App list IDs matching a web `host` (domain or subdomain) after exclusion checks.
#[must_use]
pub fn matching_host_app_list_ids(bundle: &PolicyBundle, host: &str) -> Vec<String> {
    let host = host.trim().trim_end_matches('.');
    if host.is_empty() {
        return Vec::new();
    }
    app_lists_for(bundle)
        .into_iter()
        .filter(|list| {
            let excluded = list
                .excluded_web_hosts
                .iter()
                .any(|h| select::web_hosts_match(h, host));
            !excluded
                && list
                    .web_hosts
                    .iter()
                    .any(|h| select::web_hosts_match(h, host))
        })
        .map(|list| list.id)
        .collect()
}

pub(crate) fn append_app_list_selectors(
    bundle: &PolicyBundle,
    hit: Option<&SelectorHit>,
    fallback_app_id: &str,
    hits: &mut Vec<SelectorRef>,
) {
    let mut app_ids: Vec<String> = Vec::new();
    let mut hosts: Vec<String> = Vec::new();
    let mut extra_categories: Vec<String> = Vec::new();
    if let Some(hit) = hit {
        if !hit.app_id.is_empty() {
            app_ids.push(hit.app_id.clone());
        }
        for selector in &hit.selectors {
            if selector.kind == "app"
                && !selector.key.is_empty()
                && !app_ids.contains(&selector.key)
            {
                app_ids.push(selector.key.clone());
            } else if selector.kind == "host"
                && !selector.key.is_empty()
                && !hosts.contains(&selector.key)
            {
                hosts.push(selector.key.clone());
            } else if selector.kind == "category"
                && !selector.key.is_empty()
                && !extra_categories.contains(&selector.key)
            {
                extra_categories.push(selector.key.clone());
            }
        }
    } else if !fallback_app_id.is_empty() {
        app_ids.push(fallback_app_id.to_owned());
    }
    if app_ids.is_empty() && !fallback_app_id.is_empty() {
        app_ids.push(fallback_app_id.to_owned());
    }
    for app_id in &app_ids {
        for list_id in matching_app_list_ids(bundle, app_id, &extra_categories) {
            let already = hits.iter().any(|s| {
                s.extension_id == APPS_EXTENSION && s.kind == "app_list" && s.key == list_id
            });
            if !already {
                hits.push(SelectorRef {
                    extension_id: APPS_EXTENSION.to_owned(),
                    kind: "app_list".to_owned(),
                    key: list_id,
                    ..SelectorRef::default()
                });
            }
        }
    }
    for host in &hosts {
        for list_id in matching_host_app_list_ids(bundle, host) {
            let already = hits.iter().any(|s| {
                s.extension_id == APPS_EXTENSION && s.kind == "app_list" && s.key == list_id
            });
            if !already {
                hits.push(SelectorRef {
                    extension_id: APPS_EXTENSION.to_owned(),
                    kind: "app_list".to_owned(),
                    key: list_id,
                    ..SelectorRef::default()
                });
            }
        }
    }
}

struct Fired<'a> {
    flow: &'a Flow,
    decision: Decision,
    step_index: usize,
    step: ResponseStep,
    lockout_until_unix_ms: i64,
    ends_at_unix_ms: i64,
    secondary_steps: Vec<ResponseStep>,
    branch_id: String,
    triggered_lockouts: Vec<Lockout>,
}

/// Returns the strictest response among matching flows, so flow order never changes the outcome.
/// Ties go to the lowest flow id.
///
/// A clock boundary re-evaluates its foreground at the context time, which is how a schedule
/// edge flips the active flow. The core does not wait for that edge. Night plans are compiled
/// on this path when the bundle still has them. With `lock_date_time`, grants, lockouts,
/// schedules, and ladder periods use `trusted_unix_ms` instead of a moved wall clock.
/// A Lock-In sensor that is down past its grace then fails closed. `offline` does not.
#[must_use]
pub fn evaluate(bundle: &PolicyBundle, ctx: &EvalContext, event: &Event) -> Verdict {
    if bundle.night_plans.is_empty() {
        let index = FlowIndex::build(bundle);
        return evaluate_indexed(bundle, &index, ctx, event);
    }
    let mut compiled = bundle.clone();
    compile_nights(&mut compiled);
    let index = FlowIndex::build(&compiled);
    evaluate_indexed(&compiled, &index, ctx, event)
}

#[must_use]
pub(crate) fn evaluate_indexed(
    bundle: &PolicyBundle,
    index: &FlowIndex,
    ctx: &EvalContext,
    event: &Event,
) -> Verdict {
    evaluate_indexed_scoped(bundle, index, ctx, event, false)
}

#[must_use]
pub(crate) fn evaluate_screen_indexed(
    bundle: &PolicyBundle,
    index: &FlowIndex,
    ctx: &EvalContext,
    event: &Event,
) -> Verdict {
    evaluate_indexed_scoped(bundle, index, ctx, event, true)
}

fn is_screen_detection_flow(flow: &Flow) -> bool {
    flow.screen_watch
        || flow
            .selects
            .iter()
            .any(|selector| selector.extension_id == select::DETECT_EXTENSION_ID)
}

#[must_use]
fn evaluate_indexed_scoped(
    bundle: &PolicyBundle,
    index: &FlowIndex,
    ctx: &EvalContext,
    event: &Event,
    screen_only: bool,
) -> Verdict {
    let Some(hit) = foreground(event) else {
        return allow();
    };
    let timed = policy_now(bundle, ctx);
    let ctx = timed.as_ref();
    if !hit.app_id.is_empty()
        && !sensors::pinned_open(bundle, hit)
        && let Some(strike) = ctx
            .strikes
            .iter()
            .filter(|strike| {
                strike.app_id == hit.app_id
                    && lockout_open(strike.suspended_until_unix_ms, ctx.now_unix_ms)
            })
            .max_by_key(|strike| strike.suspended_until_unix_ms)
    {
        let explanation = Explanation {
            headline: "App suspended".to_owned(),
            detail: "Repeated blocks triggered a temporary suspension.".to_owned(),
            ..Explanation::default()
        };
        let action = BlockAction {
            dismiss: true,
            suspend_package: strike.os_suspend,
            ..BlockAction::default()
        };
        return Verdict {
            decision: Decision::Block.into(),
            flow_id: "package-strike-suspension".to_owned(),
            explanation: Some(explanation.clone()),
            step: Some(ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(action)),
                explanation: Some(explanation),
                ..ResponseStep::default()
            }),
            lockout_until_unix_ms: strike.suspended_until_unix_ms,
            ..Verdict::default()
        };
    }
    let matcher = index.matcher();
    let gates = Gates {
        ctx,
        matcher,
        profiles: &bundle.profiles,
    };
    let mut hits = hit_selectors(&hit.selectors, &hit.detections, bundle.categories.as_ref());
    append_app_list_selectors(bundle, Some(hit), "", &mut hits);
    let mut fired: Vec<Fired<'_>> = index
        .candidates(&hits)
        .into_iter()
        .filter_map(|flow_index| {
            let flow = bundle.flows.get(flow_index)?;
            if screen_only && !is_screen_detection_flow(flow) {
                return None;
            }
            let branch_hit = !flow.punishments.is_empty()
                && flow
                    .punishments
                    .iter()
                    .any(|branch| punishment_branch_matches(matcher, flow, branch, &hits));
            let flow_hit = matcher.flow_matches(flow, &hits)
                || branch_hit
                || (flow_lockout_open(ctx, flow)
                    && matcher.screen_watch_lockout_applies(flow, &hits));
            if !applies(flow, bundle, ctx) || !flow_hit {
                return None;
            }
            if !active::is_guard_flow(flow)
                && active::target_released(ctx, &flow.id, &hit.app_id, &hits)
            {
                return None;
            }
            Some(flow)
        })
        .filter_map(|flow| fire(flow, ctx, &gates, matcher, &target_key(hit), &hits))
        .collect();
    fired.sort_by(|a, b| {
        ladder::strictness(b.decision)
            .cmp(&ladder::strictness(a.decision))
            .then_with(|| a.flow.id.cmp(&b.flow.id))
    });

    let verdict = match fired.first() {
        Some(top) => {
            let mut triggered_lockouts = Vec::new();
            for item in &fired {
                triggered_lockouts.extend(item.triggered_lockouts.iter().cloned());
            }
            let any_disable_notifications = fired.iter().any(|item| {
                step_disables_notifications(&item.step)
                    || item.secondary_steps.iter().any(step_disables_notifications)
            });
            let mut top_step = top.step.clone();
            if any_disable_notifications
                && let Some(response_step::Action::Block(block)) = top_step.action.as_mut()
            {
                block.disable_notifications = true;
            }
            Verdict {
                decision: top.decision.into(),
                flow_id: top.flow.id.clone(),
                step_index: i32::try_from(top.step_index).unwrap_or(i32::MAX),
                explanation: top
                    .step
                    .explanation
                    .clone()
                    .or_else(|| top.flow.explanation.clone()),
                notify_buddy: top.step.notify_buddy
                    || top.secondary_steps.iter().any(|s| s.notify_buddy),
                step: Some(top_step),
                contributing_flow_ids: fired.iter().map(|f| f.flow.id.clone()).collect(),
                ends_at_unix_ms: top.ends_at_unix_ms,
                lockout_until_unix_ms: top.lockout_until_unix_ms,
                intention: top.flow.intention.clone(),
                secondary_steps: top.secondary_steps.clone(),
                branch_id: top.branch_id.clone(),
                triggered_lockouts,
            }
        }
        None => allow(),
    };
    let watched = sensors::apply(bundle, ctx, event, verdict, matcher);
    let watched = fallback::apply(bundle, event, watched);
    if sensors::pinned_open(bundle, hit) {
        return allow();
    }
    watched
}

fn step_disables_notifications(step: &ResponseStep) -> bool {
    matches!(
        step.action.as_ref(),
        Some(response_step::Action::Block(block)) if block.disable_notifications
    )
}

fn foreground(event: &Event) -> Option<&SelectorHit> {
    match event.kind.as_ref() {
        Some(event::Kind::Hit(hit)) => Some(hit),
        Some(event::Kind::Clock(boundary)) => boundary.foreground.as_ref(),
        _ => None,
    }
}

/// A locked clock with no trusted instant. Grants and lockouts stay, and a
/// schedule does not follow the wall.
const HELD_NOW_MS: i64 = i64::MIN;

/// `lock_date_time` means the wall clock is not what a block or a grant expires on.
pub(crate) fn policy_now<'a>(bundle: &PolicyBundle, ctx: &'a EvalContext) -> Cow<'a, EvalContext> {
    if !date_time_locked(bundle, ctx) {
        return Cow::Borrowed(ctx);
    }
    let trusted = ctx.trusted_unix_ms;
    if trusted == 0 {
        if ctx.now_unix_ms == HELD_NOW_MS {
            return Cow::Borrowed(ctx);
        }
        let mut adjusted = ctx.clone();
        adjusted.now_unix_ms = HELD_NOW_MS;
        return Cow::Owned(adjusted);
    }
    if trusted == ctx.now_unix_ms {
        return Cow::Borrowed(ctx);
    }
    let mut adjusted = ctx.clone();
    adjusted.now_unix_ms = trusted;
    Cow::Owned(adjusted)
}

fn date_time_locked(bundle: &PolicyBundle, ctx: &EvalContext) -> bool {
    let Some(protections) = bundle
        .commitment
        .as_ref()
        .and_then(|commitment| {
            commitment
                .levels
                .iter()
                .find(|level| level.id == commitment.active_level_id)
        })
        .and_then(|level| level.protections.as_ref())
    else {
        return false;
    };
    match ctx.platform() {
        lockin_proto::common::v1::Platform::Linux => protections
            .linux
            .as_ref()
            .is_some_and(|linux| linux.lock_date_time),
        lockin_proto::common::v1::Platform::Macos => protections
            .macos
            .as_ref()
            .is_some_and(|macos| macos.lock_date_time),
        lockin_proto::common::v1::Platform::Ios => protections
            .ios
            .as_ref()
            .is_some_and(|ios| ios.lock_date_time),
        lockin_proto::common::v1::Platform::Android
        | lockin_proto::common::v1::Platform::Unspecified
        | lockin_proto::common::v1::Platform::Web => protections
            .android
            .as_ref()
            .is_some_and(|android| android.lock_date_time),
    }
}

fn allow() -> Verdict {
    Verdict {
        decision: Decision::Allow.into(),
        ..Verdict::default()
    }
}

/// Counts continuous foreground use, evaluates, and writes a cooldown lockout.
///
/// Once `session_minutes` reaches the gate's `use_minutes`, [`evaluate`] stamps
/// `wait_minutes` onto the block. This stores that deadline with [`write_lockout`]
/// and starts the stretch over, so the gate stops and the lockout is what holds
/// the block. A lockout that did not come from a passing cooldown is left for the caller.
#[must_use]
pub fn observe_use(
    bundle: &PolicyBundle,
    ctx: &mut EvalContext,
    usage: &mut ContinuousUse,
    event: &Event,
) -> Verdict {
    usage.note(ctx, event);
    let verdict = evaluate(bundle, ctx, event);
    if verdict.decision() != Decision::Block || verdict.lockout_until_unix_ms <= 0 {
        return verdict;
    }
    let wait = bundle
        .flows
        .iter()
        .find(|flow| flow.id == verdict.flow_id)
        .map_or(0, |flow| gate::cooldown_wait(ctx, flow.gate.as_ref()));
    if wait <= 0 {
        return verdict;
    }
    write_lockout(ctx, &verdict);
    usage.restart(ctx, ctx.now_unix_ms);
    verdict
}

/// Stores a block lockout from `verdict` onto `ctx`.
///
/// [`evaluate`] only stamps `lockout_until_unix_ms`. Call this with that same context
/// before the clock moves. The next evaluation then keeps the flow blocked until the
/// deadline, including after the gate that produced the block has stopped passing.
pub fn write_lockout(ctx: &mut EvalContext, verdict: &Verdict) {
    if !verdict.triggered_lockouts.is_empty() {
        for item in &verdict.triggered_lockouts {
            upsert_lockout(&mut ctx.lockouts, item);
        }
        return;
    }
    let until = verdict.lockout_until_unix_ms;
    if verdict.decision() != Decision::Block || verdict.flow_id.is_empty() || until <= 0 {
        return;
    }
    upsert_lockout(
        &mut ctx.lockouts,
        &Lockout {
            flow_id: verdict.flow_id.clone(),
            until_unix_ms: until,
            branch_id: verdict.branch_id.clone(),
        },
    );
}

fn upsert_lockout(lockouts: &mut Vec<Lockout>, next: &Lockout) {
    if next.flow_id.is_empty() || next.until_unix_ms <= 0 {
        return;
    }
    if let Some(existing) = lockouts
        .iter_mut()
        .find(|l| l.flow_id == next.flow_id && l.branch_id == next.branch_id)
    {
        if next.until_unix_ms > existing.until_unix_ms {
            existing.until_unix_ms = next.until_unix_ms;
        }
        return;
    }
    lockouts.push(next.clone());
}

fn target_key(hit: &SelectorHit) -> String {
    if !hit.app_id.is_empty() {
        return hit.app_id.clone();
    }
    hit.selectors
        .iter()
        .find(|selector| selector.kind == "app" && !selector.key.is_empty())
        .or_else(|| hit.selectors.first())
        .map_or_default(|selector| selector.key.clone())
}

fn flow_lockout_open(ctx: &EvalContext, flow: &Flow) -> bool {
    ctx.lockouts.iter().any(|lockout| {
        lockout.flow_id == flow.id && lockout_open(lockout.until_unix_ms, ctx.now_unix_ms)
    })
}

pub(crate) fn flow_lockout_until(ctx: &EvalContext, flow: &Flow) -> Option<i64> {
    ctx.lockouts
        .iter()
        .filter(|lockout| {
            lockout.flow_id == flow.id && lockout_open(lockout.until_unix_ms, ctx.now_unix_ms)
        })
        .map(|lockout| lockout.until_unix_ms)
        .max()
}

fn branch_lockout_until(ctx: &EvalContext, flow: &Flow, branch_id: &str) -> Option<i64> {
    ctx.lockouts
        .iter()
        .filter(|lockout| {
            lockout.flow_id == flow.id
                && (lockout.branch_id.is_empty() || lockout.branch_id == branch_id)
                && lockout_open(lockout.until_unix_ms, ctx.now_unix_ms)
        })
        .map(|lockout| lockout.until_unix_ms)
        .max()
}

pub(crate) fn punishment_branch_matches(
    matcher: &select::Matcher,
    flow: &Flow,
    branch: &lockin_proto::policy::v1::PunishmentBranch,
    hits: &[SelectorRef],
) -> bool {
    if branch.match_detected_targets || branch.targets.is_empty() {
        return matcher.flow_matches(flow, hits);
    }
    let proxy = Flow {
        select_mode: lockin_proto::policy::v1::SelectMode::Listed.into(),
        selects: branch.targets.clone(),
        exceptions: flow.exceptions.clone(),
        ..Flow::default()
    };
    matcher.flow_matches(&proxy, hits)
}

fn branch_alarm_targetless(branch: &lockin_proto::policy::v1::PunishmentBranch) -> bool {
    branch.targets.is_empty()
        && !branch.match_detected_targets
        && branch.respond.as_ref().is_some_and(|l| {
            l.steps
                .iter()
                .any(|s| matches!(s.action, Some(response_step::Action::Alarm(_))))
        })
}

pub(crate) fn compute_branch_lockout_until(
    branch: &lockin_proto::policy::v1::PunishmentBranch,
    step: &ResponseStep,
    ctx: &EvalContext,
    existing_until: i64,
) -> i64 {
    let mut until = existing_until;
    if branch.active_minutes > 0 {
        until = until.max(
            ctx.now_unix_ms
                .saturating_add(i64::from(branch.active_minutes).saturating_mul(MINUTE_MS)),
        );
    }
    if branch.active_days > 0 {
        until = until.max(
            ctx.now_unix_ms
                .saturating_add(i64::from(branch.active_days).saturating_mul(24 * 60 * MINUTE_MS)),
        );
    }
    let step_lockout_min = ladder::lockout_minutes(step);
    if step_lockout_min > 0 {
        until = until.max(
            ctx.now_unix_ms
                .saturating_add(i64::from(step_lockout_min).saturating_mul(MINUTE_MS)),
        );
    }
    let step_rest_of_day = matches!(
        step.action.as_ref(),
        Some(response_step::Action::Block(block)) if block.lockout_rest_of_day
    );
    if (branch.active_rest_of_day || step_rest_of_day) && ctx.now_unix_ms != HELD_NOW_MS {
        until = until.max(ladder::next_day_start_unix_ms(
            ctx.now_unix_ms,
            ctx.utc_offset_minutes,
            ctx.day_starts_minute,
        ));
    }
    until
}

/// Evaluates background signal-driven flows (e.g. Driving, Downloads, external companions)
/// and returns timed lockouts to persist even when no punished app is currently open.
#[must_use]
pub fn evaluate_signal_lockouts(bundle: &PolicyBundle, ctx: &EvalContext) -> Vec<Lockout> {
    let timed = policy_now(bundle, ctx);
    let ctx = timed.as_ref();
    let matcher = select::Matcher::new(&bundle.extensions);
    let gates = Gates {
        ctx,
        matcher: &matcher,
        profiles: &bundle.profiles,
    };
    let mut out = Vec::new();
    for flow in &bundle.flows {
        if !applies(flow, bundle, ctx) || flow.punishments.is_empty() {
            continue;
        }
        // Only proactively latch flows that have an explicit trigger gate (so
        // bare app-block rules without a signal gate don't fire on background ticks).
        let has_flow_gate = flow.gate.is_some();
        if has_flow_gate && !gates.passes(flow.gate.as_ref(), &flow.selects) {
            continue;
        }
        for branch in &flow.punishments {
            if branch.targets.is_empty() && !branch.match_detected_targets {
                continue;
            }
            if !has_flow_gate && branch.trigger_gate.is_none() {
                continue;
            }
            if branch.trigger_gate.is_some()
                && !gates.passes(branch.trigger_gate.as_ref(), &flow.selects)
            {
                continue;
            }
            if branch.clear_gate.is_some()
                && gates.passes(branch.clear_gate.as_ref(), &flow.selects)
            {
                continue;
            }
            let branch_flow = Flow {
                id: flow.id.clone(),
                respond: branch.respond.clone().or_else(|| flow.respond.clone()),
                ..Flow::default()
            };
            let attempt = ladder::attempt(&branch_flow, ctx);
            let Some((_, step)) = ladder::pick(&branch_flow, attempt, &gates) else {
                continue;
            };
            if ladder::decision(&step) != Decision::Block {
                continue;
            }
            let until = compute_branch_lockout_until(branch, &step, ctx, 0);
            if until > ctx.now_unix_ms {
                out.push(Lockout {
                    flow_id: flow.id.clone(),
                    until_unix_ms: until,
                    branch_id: branch.id.clone(),
                });
            }
        }
    }
    out
}

fn fire<'a>(
    flow: &'a Flow,
    ctx: &EvalContext,
    gates: &Gates<'_>,
    matcher: &select::Matcher,
    target_key: &str,
    hits: &[SelectorRef],
) -> Option<Fired<'a>> {
    let locked_until = flow_lockout_until(ctx, flow);
    let screen_ready = screen_content_ready(flow, hits);
    if !screen_ready && locked_until.is_none() {
        return None;
    }
    let gates_pass = gates.passes(flow.gate.as_ref(), &flow.selects);
    if !gates_pass && locked_until.is_none() {
        return None;
    }
    if !flow.punishments.is_empty() {
        let any_targeted_matched = flow.punishments.iter().any(|b| {
            !branch_alarm_targetless(b) && punishment_branch_matches(matcher, flow, b, hits)
        });
        let mut fired_branches: Vec<Fired<'a>> = Vec::new();
        for branch in &flow.punishments {
            let matches_hit = punishment_branch_matches(matcher, flow, branch, hits)
                || (any_targeted_matched && branch_alarm_targetless(branch));
            if !matches_hit {
                continue;
            }
            let b_locked = branch_lockout_until(ctx, flow, &branch.id);
            if branch.trigger_gate.is_some()
                && !gates.passes(branch.trigger_gate.as_ref(), &flow.selects)
                && b_locked.is_none()
            {
                continue;
            }
            if branch.clear_gate.is_some()
                && gates.passes(branch.clear_gate.as_ref(), &flow.selects)
            {
                continue;
            }
            let branch_flow = Flow {
                id: flow.id.clone(),
                respond: branch.respond.clone().or_else(|| flow.respond.clone()),
                ..Flow::default()
            };
            let attempt = ladder::attempt(&branch_flow, ctx);
            let Some((step_index, step)) = ladder::pick(&branch_flow, attempt, gates) else {
                continue;
            };
            let decision = ladder::decision(&step);
            if decision == Decision::Allow && b_locked.is_none() {
                continue;
            }
            let until = if decision == Decision::Block || b_locked.is_some() {
                compute_branch_lockout_until(branch, &step, ctx, b_locked.unwrap_or(0))
            } else {
                0
            };
            let triggered_lockouts = if until > ctx.now_unix_ms {
                vec![Lockout {
                    flow_id: flow.id.clone(),
                    until_unix_ms: until,
                    branch_id: branch.id.clone(),
                }]
            } else {
                Vec::new()
            };
            fired_branches.push(Fired {
                flow,
                decision: if b_locked.is_some() {
                    Decision::Block
                } else {
                    decision
                },
                step_index,
                step,
                lockout_until_unix_ms: until,
                ends_at_unix_ms: 0,
                secondary_steps: Vec::new(),
                branch_id: branch.id.clone(),
                triggered_lockouts,
            });
        }
        if !fired_branches.is_empty() {
            // Pick strictest branch (first-wins on tie) and attach all sibling
            // parallel steps & lockouts so concurrent punishments all execute.
            let mut best_idx = 0usize;
            for idx in 1..fired_branches.len() {
                if ladder::strictness(fired_branches[idx].decision)
                    > ladder::strictness(fired_branches[best_idx].decision)
                {
                    best_idx = idx;
                }
            }
            let mut primary = fired_branches.remove(best_idx);
            for sibling in fired_branches {
                primary.secondary_steps.push(sibling.step);
                primary
                    .triggered_lockouts
                    .extend(sibling.triggered_lockouts);
                primary.lockout_until_unix_ms = primary
                    .lockout_until_unix_ms
                    .max(sibling.lockout_until_unix_ms);
            }
            return Some(primary);
        }
        if flow.respond.as_ref().is_none_or(|l| l.steps.is_empty()) {
            return None;
        }
    }
    let attempt = ladder::attempt(flow, ctx);
    let (mut step_index, mut step) = ladder::pick(flow, attempt, gates)?;
    let picked = ladder::decision(&step);
    let held = reflect::apply(&flow.id, ctx, &step, picked);
    let mut decision = held.decision;
    let mut ends_at_unix_ms = held.ends_at_unix_ms;
    if let Some(stay) = pause::apply(flow, ctx, target_key, step_index, attempt) {
        match stay {
            pause::Stay::Holding {
                step_index: index,
                step: delay_step,
                ends_at_unix_ms: ready,
            } => {
                step_index = index;
                step = *delay_step;
                decision = Decision::Friction;
                ends_at_unix_ms = ready;
            }
            pause::Stay::Opened if locked_until.is_none() => return None,
            pause::Stay::Opened => {}
        }
    }
    let block_rest_of_day = matches!(
        step.action.as_ref(),
        Some(response_step::Action::Block(block)) if block.lockout_rest_of_day
    );
    let lockout =
        ladder::lockout_minutes(&step).max(gates.cooldown_wait_minutes(flow.gate.as_ref()));
    let mut lockout_until_unix_ms = if decision == Decision::Block {
        let mut until = if lockout > 0 {
            ctx.now_unix_ms
                .saturating_add(i64::from(lockout).saturating_mul(MINUTE_MS))
        } else {
            0
        };
        if block_rest_of_day && ctx.now_unix_ms != HELD_NOW_MS {
            until = until.max(ladder::next_day_start_unix_ms(
                ctx.now_unix_ms,
                ctx.utc_offset_minutes,
                ctx.day_starts_minute,
            ));
        }
        until
    } else {
        0
    };
    if let Some(until) = locked_until {
        decision = Decision::Block;
        lockout_until_unix_ms = lockout_until_unix_ms.max(until);
    }
    let triggered_lockouts = if lockout_until_unix_ms > ctx.now_unix_ms {
        vec![Lockout {
            flow_id: flow.id.clone(),
            until_unix_ms: lockout_until_unix_ms,
            branch_id: String::new(),
        }]
    } else {
        Vec::new()
    };
    (decision != Decision::Allow).then_some(Fired {
        flow,
        decision,
        step_index,
        step,
        lockout_until_unix_ms,
        ends_at_unix_ms,
        secondary_steps: Vec::new(),
        branch_id: String::new(),
        triggered_lockouts,
    })
}

/// True when `scope` applies to the evaluating device & platform.
pub(crate) fn device_scope_matches(
    scope: Option<&lockin_proto::common::v1::DeviceScope>,
    ctx: &EvalContext,
) -> bool {
    match scope.and_then(|s| s.kind.as_ref()) {
        Some(device_scope::Kind::Only(list)) => {
            !ctx.device_id.is_empty() && list.device_ids.contains(&ctx.device_id)
        }
        Some(device_scope::Kind::Platforms(list)) => list.platforms.contains(&ctx.platform),
        Some(device_scope::Kind::All(_)) | None => true,
    }
}

/// Enabled, in an active profile, scoped to this device, and not suspended by a grant.
pub(crate) fn applies(flow: &Flow, bundle: &PolicyBundle, ctx: &EvalContext) -> bool {
    let profile_ok = flow.profile_id.is_empty()
        || bundle
            .profiles
            .iter()
            .any(|p| p.id == flow.profile_id && profile_active(p, ctx));
    let device_ok = device_scope_matches(flow.device_scope.as_ref(), ctx);
    flow.enabled && profile_ok && device_ok && !suspended(flow, bundle, ctx)
}

/// Whether a confirmed, app-scoped screen hold can still be enforced on this open.
///
/// The caller binds the hold to the app that supplied the frame. The visual
/// trigger is not evaluated again; the live profile, exceptions, and passes are.
#[must_use]
pub fn screen_hold_in_force(
    bundle: &PolicyBundle,
    ctx: &EvalContext,
    event: &Event,
    verdict: &Verdict,
) -> bool {
    let timed = policy_now(bundle, ctx);
    let ctx = timed.as_ref();
    let Some(hit) = foreground(event) else {
        return false;
    };
    if verdict.decision() != Decision::Block
        || !lockout_open(verdict.lockout_until_unix_ms, ctx.now_unix_ms)
        || sensors::pinned_open(bundle, hit)
    {
        return false;
    }
    let Some(flow) = bundle.flows.iter().find(|f| f.id == verdict.flow_id) else {
        return false;
    };
    let matcher = select::Matcher::new(&bundle.extensions);
    let mut hits = hit_selectors(&hit.selectors, &hit.detections, bundle.categories.as_ref());
    append_app_list_selectors(bundle, Some(hit), "", &mut hits);
    if !active::is_guard_flow(flow) && active::target_released(ctx, &flow.id, &hit.app_id, &hits) {
        return false;
    }
    if !applies(flow, bundle, ctx) || !matcher.screen_watch_lockout_applies(flow, &hits) {
        return false;
    }
    if verdict.branch_id.is_empty() {
        return true;
    }
    let gates = Gates {
        ctx,
        matcher: &matcher,
        profiles: &bundle.profiles,
    };
    flow.punishments.iter().any(|branch| {
        branch.id == verdict.branch_id
            && (branch.match_detected_targets || branch.targets.is_empty())
            && branch
                .clear_gate
                .as_ref()
                .is_none_or(|gate| !gates.passes(Some(gate), &flow.selects))
    })
}

fn lockout_open(until_unix_ms: i64, now_unix_ms: i64) -> bool {
    if now_unix_ms == HELD_NOW_MS {
        return until_unix_ms > 0;
    }
    until_unix_ms > now_unix_ms
}

pub(crate) fn grant_open(starts_at_unix_ms: i64, ends_at_unix_ms: i64, now_unix_ms: i64) -> bool {
    if now_unix_ms == HELD_NOW_MS {
        return ends_at_unix_ms > 0;
    }
    starts_at_unix_ms <= now_unix_ms && now_unix_ms < ends_at_unix_ms
}

pub(crate) fn suspended(flow: &Flow, bundle: &PolicyBundle, ctx: &EvalContext) -> bool {
    ctx.grants
        .iter()
        .filter(|grant| {
            grant_open(
                grant.starts_at_unix_ms,
                grant.ends_at_unix_ms,
                ctx.now_unix_ms,
            )
        })
        .filter_map(|grant| grant.scope.as_ref().and_then(|scope| scope.kind.as_ref()))
        .any(|scope| match scope {
            grant_scope::Kind::Device(_) => true,
            grant_scope::Kind::Flow(grant) => grant.flow_id == flow.id,
            grant_scope::Kind::Profile(grant) => {
                !flow.profile_id.is_empty() && grant.profile_id == flow.profile_id
            }
            grant_scope::Kind::NightPass(grant) => bundle.night_plans.iter().any(|plan| {
                plan.id == grant.night_plan_id
                    && !plan.profile_id.is_empty()
                    && plan.profile_id == flow.profile_id
            }),
            grant_scope::Kind::BlockRelease(grant) => {
                grant.flow_id == flow.id && grant.target_key.is_empty()
            }
            grant_scope::Kind::GeneralPass(grant) => {
                let package_match = !grant.package_name.is_empty()
                    && flow.selects.iter().any(|selector| {
                        (selector.kind == "app" || selector.extension_id == "lockin.builtin.apps")
                            && (selector.key == grant.package_name
                                || selector
                                    .params
                                    .get("package_name")
                                    .is_some_and(|pkg| pkg == &grant.package_name))
                    });
                let domain_match = !grant.domain.is_empty()
                    && flow.selects.iter().any(|selector| {
                        (selector.kind == "host" || selector.kind == "domain")
                            && (selector.key.eq_ignore_ascii_case(&grant.domain)
                                || select::is_same_or_subdomain(&selector.key, &grant.domain)
                                || select::is_same_or_subdomain(&grant.domain, &selector.key))
                    });
                package_match || domain_match
            }
            _ => false,
        })
}

#[cfg(test)]
mod barrier_tests;
#[cfg(test)]
mod cooldown_tests;
#[cfg(test)]
mod detect_tests;
#[cfg(test)]
mod lockout_tests;
#[cfg(test)]
mod night_tests;
#[cfg(test)]
mod pause_tests;
#[cfg(test)]
mod period_tests;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod punishment_tests;
#[cfg(test)]
mod reflect_tests;
#[cfg(test)]
mod sensor_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod hydrogen_tests {
    use super::*;
    use lockin_proto::detect::v1::{AppCatalog, AppCatalogEntry};
    use lockin_proto::extension::v1::{ExtensionManifest, SelectorMatch, SelectorSpec};
    use lockin_proto::policy::v1::{PackageStrike, ResponseLadder, ResponseStep, response_step};

    fn app_selector(pkg: &str) -> SelectorRef {
        SelectorRef {
            extension_id: APPS_EXTENSION.to_owned(),
            kind: "app".to_owned(),
            key: pkg.to_owned(),
            ..SelectorRef::default()
        }
    }

    fn app_list_selector(list_id: &str) -> SelectorRef {
        SelectorRef {
            extension_id: APPS_EXTENSION.to_owned(),
            kind: "app_list".to_owned(),
            key: list_id.to_owned(),
            ..SelectorRef::default()
        }
    }

    fn block_flow(id: &str, selects: Vec<SelectorRef>, block: BlockAction) -> Flow {
        Flow {
            id: id.to_owned(),
            enabled: true,
            selects,
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    node_id: "block".to_owned(),
                    action: Some(response_step::Action::Block(block)),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }
    }

    fn app_hit_event(app_id: &str, selectors: Vec<SelectorRef>, now: i64) -> Event {
        Event {
            at_unix_ms: now,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: app_id.to_owned(),
                selectors,
                ..SelectorHit::default()
            })),
            ..Event::default()
        }
    }

    #[test]
    fn curated_app_lists_and_user_overrides_work() {
        let curated = default_curated_app_lists();
        assert_eq!(curated.len(), 8);
        let ids: Vec<&str> = curated.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "social",
                "games",
                "shortform-video",
                "messaging",
                "shopping",
                "browsers",
                "dating",
                "gambling",
            ]
        );
        assert!(curated.iter().all(|list| list.builtin));
        assert!(
            curated
                .iter()
                .find(|list| list.id == "games")
                .is_some_and(|list| list.auto_match_enabled)
        );
        assert!(
            curated
                .iter()
                .filter(|list| list.id != "games")
                .all(|list| !list.auto_match_enabled)
        );
        assert!(
            curated
                .iter()
                .find(|list| list.id == "social")
                .is_some_and(|list| {
                    list.app_ids
                        .iter()
                        .any(|id| id == "com.instagram.barcelona")
                        && !list.app_ids.iter().any(|id| id == "com.threads.android")
                })
        );
        assert!(
            curated
                .iter()
                .find(|list| list.id == "browsers")
                .is_some_and(|list| list.app_ids.iter().any(|id| id == "org.mozilla.firefox"))
        );

        let mut custom_social = curated[0].clone();
        custom_social
            .excluded_app_ids
            .push("com.instagram.android".to_owned());
        let bundle = PolicyBundle {
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                app_lists: vec![custom_social],
                ..Default::default()
            }),
            ..PolicyBundle::default()
        };
        let lists = app_lists_for(&bundle);
        assert_eq!(lists.len(), 8);
        let social = lists.iter().find(|l| l.id == "social").expect("social");
        assert!(
            social
                .excluded_app_ids
                .contains(&"com.instagram.android".to_owned())
        );
    }

    #[test]
    fn app_list_matching_uses_seeded_packages_exclusions_and_categories() {
        let mut social_override = default_curated_app_lists()
            .into_iter()
            .find(|l| l.id == "social")
            .unwrap();
        social_override
            .excluded_app_ids
            .push("com.reddit.frontpage".to_owned());

        let mut games_no_auto = default_curated_app_lists()
            .into_iter()
            .find(|l| l.id == "games")
            .unwrap();
        games_no_auto.auto_match_enabled = false;

        let bundle = PolicyBundle {
            flows: vec![
                block_flow(
                    "block-social",
                    vec![app_list_selector("social")],
                    BlockAction::default(),
                ),
                block_flow(
                    "block-games",
                    vec![app_list_selector("games")],
                    BlockAction::default(),
                ),
                block_flow(
                    "block-gambling",
                    vec![app_list_selector("gambling")],
                    BlockAction::default(),
                ),
            ],
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                app_lists: vec![social_override, games_no_auto],
                ..Default::default()
            }),
            app_catalog: Some(AppCatalog {
                entries: vec![AppCatalogEntry {
                    app_id: "com.supercell.clash".to_owned(),
                    category_ids: vec!["games".to_owned()],
                    ..AppCatalogEntry::default()
                }],
                ..AppCatalog::default()
            }),
            ..PolicyBundle::default()
        };

        let ctx = EvalContext::default();
        // Seeded package in social matches.
        let ig = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.instagram.android",
                vec![app_selector("com.instagram.android")],
                1_000,
            ),
        );
        assert_eq!(ig.decision(), Decision::Block);
        assert_eq!(ig.flow_id, "block-social");

        // Excluded package in social does not match even if seeded.
        let reddit = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.reddit.frontpage",
                vec![app_selector("com.reddit.frontpage")],
                1_000,
            ),
        );
        assert_eq!(reddit.decision(), Decision::Allow);

        // Android's social bucket must not pull chat, SMS, or Contacts into Social Media.
        for package in [
            "com.discord",
            "com.whatsapp",
            "com.google.android.apps.messaging",
            "com.google.android.contacts",
            "com.google.android.dialer",
        ] {
            let verdict = evaluate(
                &bundle,
                &ctx,
                &app_hit_event(
                    package,
                    vec![
                        app_selector(package),
                        SelectorRef {
                            extension_id: APPS_EXTENSION.to_owned(),
                            kind: "category".to_owned(),
                            key: "social".to_owned(),
                            ..SelectorRef::default()
                        },
                    ],
                    1_000,
                ),
            );
            assert_eq!(verdict.decision(), Decision::Allow, "{package}");
            assert!(
                !matching_app_list_ids(&bundle, package, &["social".to_owned()])
                    .iter()
                    .any(|id| id == "social")
            );
        }
        assert!(
            matching_app_list_ids(
                &PolicyBundle::default(),
                "com.instagram.android",
                &["social".to_owned()],
            )
            .iter()
            .any(|id| id == "social")
        );
        assert!(
            !matching_app_list_ids(
                &PolicyBundle::default(),
                "com.example.feed",
                &["social".to_owned()],
            )
            .iter()
            .any(|id| id == "social"),
            "Android's social bucket does not join Social Media"
        );
        assert!(
            matching_app_list_ids(
                &PolicyBundle::default(),
                "com.example.unlistedgame",
                &["games".to_owned()],
            )
            .iter()
            .any(|id| id == "games"),
            "a game category still joins Games"
        );
        assert!(
            matching_app_list_ids(&PolicyBundle::default(), "org.mozilla.firefox", &[])
                .iter()
                .any(|id| id == "browsers")
        );
        let mut social_on = default_curated_app_lists()
            .into_iter()
            .find(|list| list.id == "social")
            .unwrap();
        social_on.auto_match_enabled = true;
        social_on.auto_category_ids = vec!["social".to_owned()];
        let social_on_bundle = PolicyBundle {
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                app_lists: vec![social_on],
                ..Default::default()
            }),
            ..PolicyBundle::default()
        };
        assert!(
            !matching_app_list_ids(
                &social_on_bundle,
                "com.google.android.contacts",
                &["social".to_owned()],
            )
            .iter()
            .any(|id| id == "social")
        );
        assert!(
            !matching_app_list_ids(
                &social_on_bundle,
                "com.example.feed",
                &["social".to_owned()],
            )
            .iter()
            .any(|id| id == "social"),
            "a saved Social Media list does not keep Android's social bucket"
        );
        assert!(
            !matching_app_list_ids(
                &PolicyBundle::default(),
                "com.microsoft.teams",
                &["social".to_owned()],
            )
            .iter()
            .any(|id| id == "social")
        );
        assert_eq!(
            matching_app_list_ids(
                &PolicyBundle::default(),
                "com.microsoft.teams",
                &["communication".to_owned()],
            ),
            vec!["messaging".to_owned()]
        );
        let mut social_comm = default_curated_app_lists()
            .into_iter()
            .find(|list| list.id == "social")
            .unwrap();
        social_comm
            .auto_category_ids
            .push("communication".to_owned());
        let widened = PolicyBundle {
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                app_lists: vec![social_comm],
                ..Default::default()
            }),
            ..PolicyBundle::default()
        };
        assert!(
            !matching_app_list_ids(
                &widened,
                "com.microsoft.teams",
                &["communication".to_owned()]
            )
            .iter()
            .any(|id| id == "social"),
            "chat stays off Social Media even if that list auto-matches communication"
        );
        assert_eq!(
            matching_app_list_ids(
                &PolicyBundle::default(),
                "com.discord",
                &["communication".to_owned()],
            ),
            vec!["messaging".to_owned()]
        );
        let mut forced_social = default_curated_app_lists()
            .into_iter()
            .find(|list| list.id == "social")
            .unwrap();
        forced_social.app_ids.push("com.discord".to_owned());
        forced_social
            .excluded_app_ids
            .push("com.instagram.android".to_owned());
        let forced = PolicyBundle {
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                app_lists: vec![forced_social],
                ..Default::default()
            }),
            ..PolicyBundle::default()
        };
        assert!(
            matching_app_list_ids(&forced, "com.discord", &[])
                .iter()
                .any(|id| id == "social")
        );
        assert!(
            !matching_app_list_ids(&forced, "com.instagram.android", &["social".to_owned()])
                .iter()
                .any(|id| id == "social")
        );

        // Auto-match disabled on games ignores AppCatalog category.
        let game = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.supercell.clash",
                vec![app_selector("com.supercell.clash")],
                1_000,
            ),
        );
        assert_eq!(game.decision(), Decision::Allow);

        // Gambling is a named list. An unknown app labeled gambling stays open.
        let bet = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.example.bet",
                vec![
                    app_selector("com.example.bet"),
                    SelectorRef {
                        extension_id: APPS_EXTENSION.to_owned(),
                        kind: "category".to_owned(),
                        key: "gambling".to_owned(),
                        ..SelectorRef::default()
                    },
                ],
                1_000,
            ),
        );
        assert_eq!(bet.decision(), Decision::Allow);
        let draftkings = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.draftkings.sportsbook",
                vec![app_selector("com.draftkings.sportsbook")],
                1_000,
            ),
        );
        assert_eq!(draftkings.decision(), Decision::Block);
        assert_eq!(draftkings.flow_id, "block-gambling");
    }

    #[test]
    fn active_package_strike_blocks_unless_pinned_open() {
        let bundle = PolicyBundle {
            apps: Some(lockin_proto::builtin::v1::AppsConfig {
                pinned_open_app_ids: vec!["dev.lockin.v2".to_owned()],
                ..Default::default()
            }),
            ..PolicyBundle::default()
        };
        let ctx = EvalContext {
            now_unix_ms: 10_000,
            strikes: vec![
                PackageStrike {
                    app_id: "com.reddit.frontpage".to_owned(),
                    suspended_until_unix_ms: 50_000,
                    os_suspend: true,
                    ..PackageStrike::default()
                },
                PackageStrike {
                    app_id: "dev.lockin.v2".to_owned(),
                    suspended_until_unix_ms: 50_000,
                    os_suspend: true,
                    ..PackageStrike::default()
                },
                PackageStrike {
                    app_id: "com.expired.app".to_owned(),
                    suspended_until_unix_ms: 10_000,
                    os_suspend: true,
                    ..PackageStrike::default()
                },
            ],
            ..EvalContext::default()
        };

        let blocked = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.reddit.frontpage",
                vec![app_selector("com.reddit.frontpage")],
                10_000,
            ),
        );
        assert_eq!(blocked.decision(), Decision::Block);
        assert_eq!(blocked.flow_id, "package-strike-suspension");
        assert_eq!(blocked.lockout_until_unix_ms, 50_000);
        let Some(response_step::Action::Block(action)) =
            blocked.step.as_ref().and_then(|s| s.action.as_ref())
        else {
            panic!("expected block action");
        };
        assert!(action.dismiss);
        assert!(action.suspend_package);
        assert_eq!(
            blocked.explanation.as_ref().map(|e| e.headline.as_str()),
            Some("App suspended")
        );

        let pinned = evaluate(
            &bundle,
            &ctx,
            &app_hit_event("dev.lockin.v2", vec![app_selector("dev.lockin.v2")], 10_000),
        );
        assert_eq!(pinned.decision(), Decision::Allow);

        let expired = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.expired.app",
                vec![app_selector("com.expired.app")],
                10_000,
            ),
        );
        assert_eq!(expired.decision(), Decision::Allow);
    }

    #[test]
    fn lockout_rest_of_day_computes_next_usage_day_boundary() {
        // 2024-01-02 03:30:00 UTC. With utc_offset=0 and day_starts_minute=240 (04:00 UTC),
        // the next usage day boundary is 2024-01-02 04:00:00 UTC (30 minutes later).
        let now_ms = 1_704_166_200_000_i64; // 2024-01-02T03:30:00Z
        let expected_boundary = now_ms + 30 * MINUTE_MS;

        let bundle = PolicyBundle {
            flows: vec![block_flow(
                "rod",
                vec![app_selector("com.example.app")],
                BlockAction {
                    lockout_rest_of_day: true,
                    lockout_minutes: 10,
                    ..BlockAction::default()
                },
            )],
            ..PolicyBundle::default()
        };
        let ctx = EvalContext {
            now_unix_ms: now_ms,
            day_starts_minute: 240,
            ..EvalContext::default()
        };
        let verdict = evaluate(
            &bundle,
            &ctx,
            &app_hit_event(
                "com.example.app",
                vec![app_selector("com.example.app")],
                now_ms,
            ),
        );
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.lockout_until_unix_ms, expected_boundary);

        // If lockout_minutes exceeds rest-of-day, max wins.
        let bundle_longer = PolicyBundle {
            flows: vec![block_flow(
                "rod-long",
                vec![app_selector("com.example.app")],
                BlockAction {
                    lockout_rest_of_day: true,
                    lockout_minutes: 90,
                    ..BlockAction::default()
                },
            )],
            ..PolicyBundle::default()
        };
        let longer = evaluate(
            &bundle_longer,
            &ctx,
            &app_hit_event(
                "com.example.app",
                vec![app_selector("com.example.app")],
                now_ms,
            ),
        );
        assert_eq!(longer.lockout_until_unix_ms, now_ms + 90 * MINUTE_MS);

        // Within final 59s before rollover, clamps to at least now + 1 minute.
        let late = expected_boundary - 15_000;
        assert_eq!(next_day_start_unix_ms(late, 0, 240), late + MINUTE_MS);
    }

    #[test]
    fn compile_and_edit_classification_support_app_list_and_new_block_flags() {
        let manifest = ExtensionManifest {
            id: APPS_EXTENSION.to_owned(),
            selectors: vec![SelectorSpec {
                kind: "app".to_owned(),
                r#match: SelectorMatch::Exact.into(),
                ..SelectorSpec::default()
            }],
            ..ExtensionManifest::default()
        };
        let flow = block_flow(
            "social-list",
            vec![app_list_selector("social")],
            BlockAction {
                suspend_package: true,
                lockout_rest_of_day: true,
                ..BlockAction::default()
            },
        );
        let bundle = PolicyBundle {
            flows: vec![flow.clone()],
            ..PolicyBundle::default()
        };
        let compiled = compile_policy(&CompileInput {
            bundle: &bundle,
            catalog: &[manifest],
            new_edit: true,
        });
        assert!(
            !compiled.flows[0]
                .diagnostics
                .iter()
                .any(|d| d.code == "not_executable")
        );

        let mut looser = flow.clone();
        if let Some(response_step::Action::Block(block)) =
            looser.respond.as_mut().unwrap().steps[0].action.as_mut()
        {
            block.suspend_package = false;
        }
        let classified = classify_flow(Some(&flow), looser, true);
        assert!(!classified.pending.is_empty());

        let mut looser_rod = flow.clone();
        if let Some(response_step::Action::Block(block)) =
            looser_rod.respond.as_mut().unwrap().steps[0]
                .action
                .as_mut()
        {
            block.lockout_rest_of_day = false;
        }
        let classified_rod = classify_flow(Some(&flow), looser_rod, true);
        assert!(!classified_rod.pending.is_empty());
    }

    #[test]
    fn overlapping_block_flows_propagate_disable_notifications() {
        let sel = SelectorRef {
            extension_id: "lockin.builtin.apps".into(),
            kind: "app".into(),
            key: "com.instagram.android".into(),
            ..SelectorRef::default()
        };
        let flow_a = block_flow("a-plain-block", vec![sel.clone()], BlockAction::default());
        let flow_b = block_flow(
            "z-quiet-block",
            vec![sel.clone()],
            BlockAction {
                disable_notifications: true,
                ..BlockAction::default()
            },
        );
        let bundle = PolicyBundle {
            flows: vec![flow_a, flow_b],
            ..PolicyBundle::default()
        };
        let event = Event {
            at_unix_ms: 1_700_000_000_000,
            kind: Some(event::Kind::Hit(SelectorHit {
                app_id: "com.instagram.android".into(),
                source: lockin_proto::policy::v1::HitSource::Notification.into(),
                selectors: vec![sel],
                ..SelectorHit::default()
            })),
            ..Event::default()
        };
        let ctx = EvalContext {
            now_unix_ms: 1_700_000_000_000,
            ..EvalContext::default()
        };
        let verdict = evaluate(&bundle, &ctx, &event);
        assert_eq!(verdict.decision(), Decision::Block);
        assert_eq!(verdict.flow_id, "a-plain-block");
        match verdict.step.as_ref().and_then(|s| s.action.as_ref()) {
            Some(response_step::Action::Block(block)) => assert!(block.disable_notifications),
            other => panic!("expected block action, got {other:?}"),
        }
    }
}
