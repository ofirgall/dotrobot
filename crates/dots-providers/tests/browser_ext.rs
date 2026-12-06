//! The browser-ext provider against fixture browsers: fake profile directories (Preferences,
//! extensions.json), a sandboxed system root and a fake `reg`. Nothing here touches the real
//! home, a real browser profile or a real system policy path.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use dots_providers::browser_ext::BrowserExtProvider;
use dots_providers::{
    Availability, Ctx, Fetcher, Op, OpKind, Output, Provider, ProviderError, Result, Spec,
};
use dots_testkit::{ConformanceFixture, RecordingRunner, conformance_test};
use serde_json::{Value, json};

const SEP: char = '\u{1f}';
const VIMIUM: &str = "dbepggeogbaibhgnhhndojpepiihcmeb";
const EDGE_VIMIUM: &str = "djnmhfbpocmdjinfoeolkdfnfbhkkgfn";
const UBLOCK: &str = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
const GUID: &str = "{d7742d87-e61d-4b78-b8a1-b469842139fa}";

struct Sandbox {
    root: tempfile::TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let sb = Sandbox {
            root: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(sb.home()).unwrap();
        sb
    }
    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }
    fn sys(&self) -> PathBuf {
        self.root.path().join("sys")
    }
    fn ctx(&self, runner: Arc<RecordingRunner>) -> Ctx {
        let mut ctx = Ctx {
            runner,
            home: self.home(),
            state_dir: self.root.path().join("state"),
            cache_dir: self.root.path().join("cache"),
            log_dir: self.root.path().join("state/logs/run-1"),
            ..Ctx::default()
        };
        ctx.env
            .insert("HOME".into(), self.home().to_string_lossy().into_owned());
        ctx.env
            .insert("DOTS_SYSTEM_TOOLS".into(), "/fake-tools".into());
        ctx
    }
    fn provider(&self, os: &str) -> BrowserExtProvider {
        BrowserExtProvider::new()
            .with_os(os)
            .with_sysroot(self.sys())
    }
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn spec(name: &str, opts: &[(&str, &str)]) -> Spec {
    opts.iter().fold(Spec::new(name), |s, (k, v)| s.opt(k, v))
}

fn op(kind: OpKind, s: Spec) -> Op {
    Op {
        kind,
        spec: s,
        version: None,
    }
}

fn run(p: &BrowserExtProvider, ctx: &Ctx, ops: &[Op]) -> Result<()> {
    for a in p.plan(ops)? {
        p.exec(ctx, &a)?;
    }
    Ok(())
}

fn install(p: &BrowserExtProvider, ctx: &Ctx, s: Spec) {
    run(p, ctx, &[op(OpKind::Install, s)]).unwrap();
}

fn remove(p: &BrowserExtProvider, ctx: &Ctx, name: &str) {
    run(p, ctx, &[op(OpKind::Remove, Spec::new(name))]).unwrap();
}

/// A Chromium profile that lists extension `id` (state 1 enabled, 0 disabled).
fn chromium_profile(root: &Path, dir: &str, id: &str, state: i64, version: &str) {
    write(
        &root.join(dir).join("Preferences"),
        &json!({"extensions": {"settings": {id: {"state": state, "manifest": {"version": version}}}}})
            .to_string(),
    );
}

/// A Chromium profile with no extensions yet (the browser has been run once).
fn empty_chromium_profile(root: &Path) {
    write(&root.join("Default/Preferences"), "{}");
}

fn mac_chrome(sb: &Sandbox) -> PathBuf {
    sb.home().join("Library/Application Support/Google/Chrome")
}
fn mac_brave(sb: &Sandbox) -> PathBuf {
    sb.home()
        .join("Library/Application Support/BraveSoftware/Brave-Browser")
}

// ------------------------------------------------------------------ extension package keys

#[test]
fn the_chrome_id_is_used_for_brave_too() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    empty_chromium_profile(&mac_brave(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    let browsers = format!("chrome{SEP}brave");
    install(
        &p,
        &ctx,
        spec("vimium", &[("chrome", VIMIUM), ("browsers", &browsers)]),
    );
    for root in [mac_chrome(&sb), mac_brave(&sb)] {
        let f = root
            .join("External Extensions")
            .join(format!("{VIMIUM}.json"));
        assert_eq!(
            read_json(&f)["external_update_url"],
            "https://clients2.google.com/service/update2/crx",
            "{f:?}"
        );
    }
}

#[test]
fn edge_has_its_own_id_and_store() {
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join("Library/Application Support/Microsoft Edge"));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    install(
        &p,
        &ctx,
        spec("vimium", &[("chrome", VIMIUM), ("edge", EDGE_VIMIUM)]),
    );
    let f = sb.home().join(format!(
        "Library/Application Support/Microsoft Edge/External Extensions/{EDGE_VIMIUM}.json"
    ));
    assert!(
        read_json(&f)["external_update_url"]
            .as_str()
            .unwrap()
            .starts_with("https://edge.microsoft.com")
    );
}

#[test]
fn only_the_browsers_found_are_targeted_by_default() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    install(
        &sb.provider("macos"),
        &ctx,
        spec("vimium", &[("chrome", VIMIUM)]),
    );
    assert!(mac_chrome(&sb).join("External Extensions").is_dir());
    assert!(!mac_brave(&sb).exists());
}

// ----------------------------------------------------------------------- install methods

#[test]
fn firefox_external_is_a_method_unsupported_error() {
    let sb = Sandbox::new();
    let p = sb.provider("macos");
    let s = spec("vimium", &[("firefox", GUID), ("method", "external")]);
    let err = p.plan(&[op(OpKind::Install, s)]).unwrap_err();
    match err {
        ProviderError::Coded { code, message, .. } => {
            assert_eq!(code, "method-unsupported");
            assert!(message.contains("policy"), "{message}");
        }
        other => panic!("{other:?}"),
    }
    // The default method is external too.
    let s = spec("vimium", &[("firefox", GUID), ("browsers", "firefox")]);
    assert!(p.plan(&[op(OpKind::Install, s)]).is_err());
}

#[test]
fn two_policy_packages_share_one_file_and_foreign_policies_survive() {
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join(".config/google-chrome"));
    let file = sb.sys().join("etc/opt/chrome/policies/managed/dots.json");
    write(&file, r#"{"HomepageLocation": "https://example.com"}"#);
    let other = sb.sys().join("etc/opt/chrome/policies/managed/corp.json");
    write(&other, r#"{"ShowHomeButton": true}"#);
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    run(
        &p,
        &ctx,
        &[
            op(
                OpKind::Install,
                spec("vimium", &[("chrome", VIMIUM), ("method", "policy")]),
            ),
            op(
                OpKind::Install,
                spec("ublock", &[("chrome", UBLOCK), ("method", "policy")]),
            ),
        ],
    )
    .unwrap();
    let doc = read_json(&file);
    let list: Vec<&str> = doc["ExtensionInstallForcelist"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(list.len(), 2, "{doc}");
    assert!(list.iter().any(|e| e.starts_with(&format!("{VIMIUM};"))));
    assert!(list.iter().any(|e| e.starts_with(&format!("{UBLOCK};"))));
    assert_eq!(doc["HomepageLocation"], "https://example.com");
    // The other policy file is not ours and is not touched.
    assert_eq!(read_json(&other), json!({"ShowHomeButton": true}));

    remove(&p, &ctx, "vimium");
    let doc = read_json(&file);
    assert_eq!(
        doc["ExtensionInstallForcelist"].as_array().unwrap().len(),
        1
    );
    assert_eq!(doc["HomepageLocation"], "https://example.com");
}

#[test]
fn removing_the_last_extension_deletes_the_policy_file() {
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join(".config/google-chrome"));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    install(
        &p,
        &ctx,
        spec("vimium", &[("chrome", VIMIUM), ("method", "policy")]),
    );
    let file = sb.sys().join("etc/opt/chrome/policies/managed/dots.json");
    assert!(file.is_file());
    remove(&p, &ctx, "vimium");
    assert!(!file.exists());
    assert!(p.installed(&ctx).unwrap().is_empty());
}

#[test]
fn managed_settings_are_rendered_into_the_policy() {
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join(".config/google-chrome"));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    let s = spec(
        "ublock",
        &[
            ("chrome", UBLOCK),
            ("method", "policy"),
            (
                "managed",
                r#"{"toOverwrite": {"trustedSiteDirectives": ["example.com"]}}"#,
            ),
        ],
    );
    install(&p, &ctx, s);
    let doc = read_json(&sb.sys().join("etc/opt/chrome/policies/managed/dots.json"));
    assert_eq!(
        doc["3rdparty"]["extensions"][UBLOCK]["toOverwrite"]["trustedSiteDirectives"][0],
        "example.com"
    );
    remove(&p, &ctx, "ublock");
    assert!(
        !sb.sys()
            .join("etc/opt/chrome/policies/managed/dots.json")
            .exists()
    );
}

#[test]
fn macos_chromium_policy_is_a_managed_preferences_plist() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let plist = sb
        .sys()
        .join("Library/Managed Preferences/com.google.Chrome.plist");
    write(
        &plist,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>HomepageLocation</key><string>https://example.com</string></dict></plist>"#,
    );
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    install(
        &p,
        &ctx,
        spec("vimium", &[("chrome", VIMIUM), ("method", "policy")]),
    );
    let text = std::fs::read_to_string(&plist).unwrap();
    assert!(
        text.contains("ExtensionInstallForcelist") && text.contains(VIMIUM),
        "{text}"
    );
    assert!(text.contains("HomepageLocation"), "{text}");
    remove(&p, &ctx, "vimium");
    let text = std::fs::read_to_string(&plist).unwrap();
    assert!(
        !text.contains(VIMIUM) && text.contains("HomepageLocation"),
        "{text}"
    );
}

#[test]
fn firefox_policy_goes_to_policies_json() {
    let sb = Sandbox::new();
    let ff = sb.home().join(".mozilla/firefox");
    write(
        &ff.join("profiles.ini"),
        "[Profile0]\nName=default\nIsRelative=1\nPath=abc.default\n",
    );
    std::fs::create_dir_all(ff.join("abc.default")).unwrap();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    install(
        &p,
        &ctx,
        spec("vimium", &[("firefox", GUID), ("method", "policy")]),
    );
    let doc = read_json(&sb.sys().join("etc/firefox/policies/policies.json"));
    let entry = &doc["policies"]["ExtensionSettings"][GUID];
    assert_eq!(entry["installation_mode"], "normal_installed");
    assert!(
        entry["install_url"]
            .as_str()
            .unwrap()
            .contains("addons.mozilla.org")
    );
}

#[test]
fn a_policy_file_dots_cannot_read_is_left_alone() {
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join(".config/google-chrome"));
    let file = sb.sys().join("etc/opt/chrome/policies/managed/dots.json");
    write(&file, "not json");
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    let err = run(
        &p,
        &ctx,
        &[op(
            OpKind::Install,
            spec("v", &[("chrome", VIMIUM), ("method", "policy")]),
        )],
    )
    .unwrap_err();
    assert!(err.to_string().contains("leaves it alone"), "{err}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
}

// ------------------------------------------------------------------------ root handling

#[test]
fn machine_wide_writes_are_root_actions() {
    let sb = Sandbox::new();
    let p = sb.provider("linux");
    let ext = spec("a", &[("chrome", VIMIUM)]);
    let pol = spec("b", &[("chrome", VIMIUM), ("method", "policy")]);
    let acts = p
        .plan(&[op(OpKind::Install, ext), op(OpKind::Install, pol)])
        .unwrap();
    assert_eq!(acts.len(), 1, "both are root on Linux: {acts:?}");
    assert!(acts[0].needs_root);
    // macOS: the user-level external method needs none, the policy does.
    let p = sb.provider("macos");
    let acts = p
        .plan(&[
            op(OpKind::Install, spec("a", &[("chrome", VIMIUM)])),
            op(
                OpKind::Install,
                spec("b", &[("chrome", VIMIUM), ("method", "policy")]),
            ),
        ])
        .unwrap();
    assert_eq!(acts.len(), 2);
    assert_eq!(
        acts.iter().map(|a| a.needs_root).collect::<Vec<_>>(),
        vec![false, true]
    );
}

#[cfg(unix)]
#[test]
fn under_sudo_an_unwritable_policy_dir_is_written_with_sudo() {
    use std::os::unix::fs::PermissionsExt;
    let sb = Sandbox::new();
    empty_chromium_profile(&sb.home().join(".config/google-chrome"));
    let managed = sb.sys().join("etc/opt/chrome/policies/managed");
    std::fs::create_dir_all(&managed).unwrap();
    std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(managed.join("probe"), "x").is_ok() {
        // Running as root: nothing is unwritable here.
        return;
    }
    let rec = Arc::new(RecordingRunner::new());
    let ctx = sb.ctx(rec.clone());
    let p = sb.provider("linux");
    let s = spec("vimium", &[("chrome", VIMIUM), ("method", "policy")]);
    let mut acts = p.plan(&[op(OpKind::Install, s.clone())]).unwrap();
    // Without the engine's sudo marker the write fails and says what to do.
    let err = p.exec(&ctx, &acts[0]).unwrap_err();
    assert!(err.to_string().contains("--with-sudo"), "{err}");
    assert_eq!(rec.count(), 0);
    // With it, the file is staged and installed by sudo.
    acts[0]
        .argv
        .splice(0..0, ["/usr/bin/sudo".to_string(), "-n".to_string()]);
    p.exec(&ctx, &acts[0]).unwrap();
    let lines = rec.lines();
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("/usr/bin/sudo -n mkdir -p")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("/usr/bin/sudo -n install -m 644")),
        "{lines:?}"
    );
    std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).unwrap();
}

// -------------------------------------------------------------- installed and pending state

#[test]
fn status_is_pending_restart_until_the_profile_shows_the_extension() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    let s = spec("vimium", &[("chrome", VIMIUM)]);
    install(&p, &ctx, s.clone());
    let installed = p.installed(&ctx).unwrap();
    assert_eq!(installed["vimium"].version, "unknown");
    assert_eq!(
        p.pending_restart(&ctx, &s).as_deref(),
        Some("restart chrome")
    );
    // The browser starts and picks the file up (disabled until the user enables it).
    chromium_profile(&mac_chrome(&sb), "Default", VIMIUM, 0, "2.1.2");
    assert_eq!(p.pending_restart(&ctx, &s), None);
    assert_eq!(p.installed(&ctx).unwrap()["vimium"].version, "2.1.2");
}

#[test]
fn a_profile_restriction_limits_where_the_extension_is_looked_for() {
    let sb = Sandbox::new();
    let root = mac_chrome(&sb);
    chromium_profile(&root, "Profile 1", VIMIUM, 1, "2.1.2");
    write(&root.join("Default/Preferences"), "{}");
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    assert!(p.enabled(&ctx, "chrome", VIMIUM, &[]));
    assert!(!p.enabled(&ctx, "chrome", VIMIUM, &["Default".to_string()]));
    assert!(p.enabled(&ctx, "chrome", VIMIUM, &["Profile 1".to_string()]));
    // Profiles are also found through `Local State`, by display name.
    write(
        &root.join("Local State"),
        &json!({"profile": {"info_cache": {"Profile 1": {"name": "Work"}}}}).to_string(),
    );
    assert!(p.enabled(&ctx, "chrome", VIMIUM, &["Work".to_string()]));
}

#[test]
fn firefox_reads_extensions_json() {
    let sb = Sandbox::new();
    let ff = sb.home().join(".mozilla/firefox");
    write(
        &ff.join("profiles.ini"),
        "[Profile0]\nIsRelative=1\nPath=abc.default\n",
    );
    write(
        &ff.join("abc.default/extensions.json"),
        &json!({"addons": [{"id": GUID, "version": "2.2.0", "active": true, "userDisabled": false}]}).to_string(),
    );
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("linux");
    install(
        &p,
        &ctx,
        spec("vimium", &[("firefox", GUID), ("method", "policy")]),
    );
    assert_eq!(p.installed(&ctx).unwrap()["vimium"].version, "2.2.0");
    assert!(p.enabled(&ctx, "firefox", GUID, &[]));
}

// -------------------------------------------------------------------- the enable step check

#[test]
fn the_enable_check_follows_the_profile() {
    let sb = Sandbox::new();
    let root = mac_chrome(&sb);
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    assert!(!p.enabled(&ctx, "chrome", VIMIUM, &[]), "no profile yet");
    chromium_profile(&root, "Default", VIMIUM, 0, "1");
    assert!(
        !p.enabled(&ctx, "chrome", VIMIUM, &[]),
        "installed but disabled"
    );
    write(
        &root.join("Default/Preferences"),
        &json!({"extensions": {"settings": {VIMIUM: {"state": 1, "disable_reasons": [1]}}}})
            .to_string(),
    );
    assert!(
        !p.enabled(&ctx, "chrome", VIMIUM, &[]),
        "disable reasons still set"
    );
    chromium_profile(&root, "Default", VIMIUM, 1, "1");
    assert!(p.enabled(&ctx, "chrome", VIMIUM, &[]));
}

// ---------------------------------------------------------------- versions and removal

#[test]
fn only_latest_is_a_version() {
    let sb = Sandbox::new();
    let p = sb.provider("macos");
    let s = spec("vimium", &[("chrome", VIMIUM)]);
    let pinned = Op {
        kind: OpKind::Install,
        spec: s.clone(),
        version: Some("1.2".into()),
    };
    match p.plan(&[pinned]).unwrap_err() {
        ProviderError::Coded { code, .. } => assert_eq!(code, "version-unsupported"),
        other => panic!("{other:?}"),
    }
    let latest = Op {
        kind: OpKind::Install,
        spec: s,
        version: Some("latest".into()),
    };
    assert!(p.plan(&[latest]).is_ok());
}

#[test]
fn removal_deletes_only_what_dots_wrote() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let ext = mac_chrome(&sb).join("External Extensions");
    write(&ext.join("someoneelse.json"), "{}");
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    assert!(ext.join(format!("{VIMIUM}.json")).is_file());
    remove(&p, &ctx, "vimium");
    assert!(!ext.join(format!("{VIMIUM}.json")).exists());
    assert!(ext.join("someoneelse.json").is_file());
}

#[test]
fn a_file_deleted_by_hand_makes_the_package_missing() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    std::fs::remove_file(
        mac_chrome(&sb)
            .join("External Extensions")
            .join(format!("{VIMIUM}.json")),
    )
    .unwrap();
    assert!(p.installed(&ctx).unwrap().is_empty());
}

#[test]
fn a_browser_added_later_makes_the_install_stale() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    let s = spec("vimium", &[("chrome", VIMIUM)]);
    install(&p, &ctx, s.clone());
    assert_eq!(p.stale_reason(&ctx, &s), None);
    empty_chromium_profile(&mac_brave(&sb));
    assert_eq!(
        p.stale_reason(&ctx, &s).as_deref(),
        Some("not set up for brave")
    );
}

#[test]
fn a_browser_dropped_from_the_list_makes_the_install_stale_and_reinstall_removes_its_file() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    empty_chromium_profile(&mac_brave(&sb));
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    let brave_file = mac_brave(&sb)
        .join("External Extensions")
        .join(format!("{VIMIUM}.json"));
    assert!(brave_file.exists());
    let narrowed = spec("vimium", &[("chrome", VIMIUM), ("browsers", "chrome")]);
    assert_eq!(
        p.stale_reason(&ctx, &narrowed).as_deref(),
        Some("still set up for brave")
    );
    install(&p, &ctx, narrowed.clone());
    assert!(!brave_file.exists());
    assert_eq!(p.stale_reason(&ctx, &narrowed), None);
}

#[test]
fn an_empty_user_data_dir_is_not_an_installed_browser() {
    // 1Password creates `Microsoft Edge/NativeMessagingHosts` on a Mac without Edge.
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let edge = sb.home().join("Library/Application Support/Microsoft Edge");
    write(
        &edge.join("NativeMessagingHosts/com.1password.1password.json"),
        "{}",
    );
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    assert!(!p.browser_present(&ctx, "edge"));
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    assert!(!edge.join("External Extensions").exists());
    write(&edge.join("Local State"), "{}");
    assert!(p.browser_present(&ctx, "edge"));
}

#[test]
fn dry_run_writes_nothing() {
    let sb = Sandbox::new();
    empty_chromium_profile(&mac_chrome(&sb));
    let mut ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    ctx.dry_run = true;
    let p = sb.provider("macos");
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    assert!(!mac_chrome(&sb).join("External Extensions").exists());
}

#[test]
fn without_a_browser_the_provider_is_unsupported() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = sb.provider("macos");
    let facts = dots_facts::Facts {
        home: sb.home().to_string_lossy().into_owned(),
        os: "macos".into(),
        ..dots_facts::Facts::default()
    };
    assert_eq!(p.availability_in(&ctx, &facts), Availability::Unsupported);
    empty_chromium_profile(&mac_chrome(&sb));
    assert!(matches!(
        p.availability_in(&ctx, &facts),
        Availability::Ready { .. }
    ));
}

// ------------------------------------------------------------------------------- latest

#[derive(Debug)]
struct Amo;

impl Fetcher for Amo {
    fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        assert!(
            url.starts_with("https://addons.mozilla.org/api/v5/addons/addon/"),
            "{url}"
        );
        Ok(br#"{"current_version": {"version": "2.3.0"}}"#.to_vec())
    }
}

#[test]
fn latest_knows_only_firefox() {
    let sb = Sandbox::new();
    let mut ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    ctx.fetcher = Arc::new(Amo);
    let p = sb.provider("linux");
    let got = p
        .latest(
            &ctx,
            &[
                spec("ff", &[("firefox", GUID)]),
                spec("cr", &[("chrome", VIMIUM)]),
            ],
        )
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got["ff"].version, "2.3.0");
    ctx.offline = true;
    assert!(
        p.latest(&ctx, &[spec("ff", &[("firefox", GUID)])])
            .unwrap()
            .is_empty()
    );
}

// ------------------------------------------------------------------------------- Windows

#[test]
fn windows_external_and_policy_use_the_registry() {
    let sb = Sandbox::new();
    let local = sb.root.path().join("local");
    empty_chromium_profile(&local.join("Google/Chrome/User Data"));
    let rec = Arc::new(RecordingRunner::new());
    let mut ctx = sb.ctx(rec.clone());
    ctx.env
        .insert("LOCALAPPDATA".into(), local.to_string_lossy().into_owned());
    // The forcelist already holds value 1 (someone else's).
    rec.on(
        &[&fake_tool("reg"), "query", r"HKLM\SOFTWARE\Policies\Google\Chrome\ExtensionInstallForcelist"],
        Output::ok("\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Policies\\Google\\Chrome\\ExtensionInstallForcelist\n    1    REG_SZ    other;https://u\n"),
    );
    let p = sb.provider("windows");
    install(&p, &ctx, spec("vimium", &[("chrome", VIMIUM)]));
    let lines = rec.lines();
    assert!(
        lines.iter().any(|l| l.starts_with(&format!(
            r"{} add HKCU\Software\Google\Chrome\Extensions\{VIMIUM} /v update_url",
            fake_tool("reg")
        ))),
        "{lines:?}"
    );
    rec.clear();
    install(
        &p,
        &ctx,
        spec("ublock", &[("chrome", UBLOCK), ("method", "policy")]),
    );
    let lines = rec.lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("/v 2 /t REG_SZ /d cjpalhdlnbpafiamejdnhcphjbkeiagm;")),
        "takes the next free value name: {lines:?}"
    );
    rec.clear();
    remove(&p, &ctx, "vimium");
    assert!(
        rec.lines().iter().any(|l| l.contains("reg delete HKCU")),
        "{:?}",
        rec.lines()
    );
}

// ------------------------------------------------------------------------- conformance

conformance_test!(browser_ext_conforms, {
    let fx = ConformanceFixture::new("present", "absent").in_process_exec();
    let home = PathBuf::from(&fx.facts.home);
    let chrome = home.join("Library/Application Support/Google/Chrome");
    empty_chromium_profile(&chrome);
    let p = BrowserExtProvider::new()
        .with_os("macos")
        .with_sysroot(fx.sandbox_dir().join("sys"))
        .package("present", &[("chrome", VIMIUM)])
        .package("absent", &[("chrome", UBLOCK)]);
    let ctx = fx.ctx();
    for a in p
        .plan(&[op(OpKind::Install, Spec::new("present"))])
        .unwrap()
    {
        assert!(p.exec(&ctx, &a).unwrap().success);
    }
    (p, fx)
});

// ------------------------------------------------------------------ installed by hand

fn registered(sb: &Sandbox, opts: &[(&str, &str)]) -> BrowserExtProvider {
    sb.provider("macos").package("vimium", opts)
}

#[test]
fn an_extension_the_profile_already_lists_counts_as_installed() {
    let sb = Sandbox::new();
    chromium_profile(&mac_chrome(&sb), "Default", VIMIUM, 1, "2.1.2");
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = registered(&sb, &[("chrome", VIMIUM)]);
    let got = p.installed(&ctx).unwrap();
    assert_eq!(got["vimium"].version, "2.1.2");
    // Nothing was written: not the ledger, not an external-extension file.
    assert!(!sb.root.path().join("state/browser-ext.json").exists());
    assert!(
        !mac_chrome(&sb)
            .join("External Extensions")
            .join(format!("{VIMIUM}.json"))
            .exists()
    );
}

#[test]
fn an_extension_in_secure_preferences_or_the_extensions_dir_counts_too() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    // Secure Preferences only, in a second profile.
    empty_chromium_profile(&mac_chrome(&sb));
    write(
        &mac_chrome(&sb).join("Profile 1/Secure Preferences"),
        &json!({"extensions": {"settings": {VIMIUM: {"state": 1, "manifest": {"version": "1.0"}}}}})
            .to_string(),
    );
    let p = registered(&sb, &[("chrome", VIMIUM)]);
    assert_eq!(p.installed(&ctx).unwrap()["vimium"].version, "1.0");

    // An unpacked copy in `Extensions/<id>` and no entry at all (Brave).
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    empty_chromium_profile(&mac_brave(&sb));
    std::fs::create_dir_all(
        mac_brave(&sb)
            .join("Default/Extensions")
            .join(VIMIUM)
            .join("2.0.0_0"),
    )
    .unwrap();
    let p = registered(&sb, &[("chrome", VIMIUM), ("browsers", "brave")]);
    assert_eq!(p.installed(&ctx).unwrap()["vimium"].version, "2.0.0");
    // On disk is not enabled: the manual action stays open.
    assert!(!p.enabled(&ctx, "brave", VIMIUM, &[]));
}

#[test]
fn an_extension_missing_from_a_target_browser_or_a_profile_is_not_installed() {
    let sb = Sandbox::new();
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    // In Chrome, but Brave (also a target) has none.
    chromium_profile(&mac_chrome(&sb), "Default", VIMIUM, 1, "2.1.2");
    empty_chromium_profile(&mac_brave(&sb));
    let both = format!("chrome{SEP}brave");
    let p = registered(&sb, &[("chrome", VIMIUM), ("browsers", &both)]);
    assert!(p.installed(&ctx).unwrap().is_empty());
    // Listed in a profile the package does not name.
    let sb2 = Sandbox::new();
    let ctx2 = sb2.ctx(Arc::new(RecordingRunner::new()));
    empty_chromium_profile(&mac_chrome(&sb2));
    chromium_profile(&mac_chrome(&sb2), "Profile 2", VIMIUM, 1, "2.1.2");
    let p = registered(&sb2, &[("chrome", VIMIUM), ("profiles", "Default")]);
    assert!(p.installed(&ctx2).unwrap().is_empty());
    let p = registered(&sb2, &[("chrome", VIMIUM), ("profiles", "Profile 2")]);
    assert!(p.installed(&ctx2).unwrap().contains_key("vimium"));
}

#[test]
fn a_policy_package_is_not_satisfied_by_a_hand_install() {
    let sb = Sandbox::new();
    chromium_profile(&mac_chrome(&sb), "Default", VIMIUM, 1, "2.1.2");
    let ctx = sb.ctx(Arc::new(RecordingRunner::new()));
    let p = registered(&sb, &[("chrome", VIMIUM), ("method", "policy")]);
    assert!(p.installed(&ctx).unwrap().is_empty());
}

/// Where `DOTS_SYSTEM_TOOLS=/fake-tools` puts a tool, with the host's separator.
fn fake_tool(name: &str) -> String {
    std::path::Path::new("/fake-tools")
        .join(name)
        .to_string_lossy()
        .into_owned()
}
