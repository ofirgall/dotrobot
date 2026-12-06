//! The built-in watcher service: the units dots generates to run `dots watch`.
//!
//! The service belongs to the owner [`OWNER`] (no package can have that name), and its unit is
//! an owned file like a package's. The text embeds the absolute path of the dots binary and the
//! environment `Dirs::resolve` reads, so a changed binary path changes the text, and with it
//! the fingerprint that restarts the service.

use std::path::Path;

use crate::{Manager, Service};

/// The owner name of the built-in services in both ledgers (`@` is not valid in a package name).
pub const OWNER: &str = "@dots";
/// The name of the watcher service.
pub const NAME: &str = "watch";
/// The launchd label of the watcher.
pub const LABEL: &str = "dev.dots.watch";

/// The unit file name for `manager`, or `None` where there is no watcher service.
pub fn unit_file(manager: Manager) -> Option<&'static str> {
    match manager {
        Manager::Launchd => Some("dev.dots.watch.plist"),
        Manager::SystemdUser => Some("dots-watch.service"),
        _ => None,
    }
}

/// The watcher as a [`Service`]: enabled and running, with its generated unit.
pub fn service(manager: Manager) -> Option<Service> {
    Some(Service {
        package: OWNER.into(),
        name: NAME.into(),
        manager,
        enabled: true,
        running: true,
        unit: Some(unit_file(manager)?.into()),
    })
}

/// The unit text for `manager`: it runs `<exe> watch` with `env` set, logging stderr to `log`
/// (launchd only: systemd keeps it in the journal).
pub fn render(
    manager: Manager,
    exe: &Path,
    env: &[(String, String)],
    log: &Path,
) -> Option<String> {
    match manager {
        Manager::Launchd => Some(plist(exe, env, log)),
        Manager::SystemdUser => Some(systemd(exe, env)),
        _ => None,
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn plist(exe: &Path, env: &[(String, String)], log: &Path) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    out.push_str(&format!("\t<key>Label</key>\n\t<string>{LABEL}</string>\n"));
    out.push_str(&format!(
        "\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t\t<string>watch</string>\n\t</array>\n",
        xml(&exe.to_string_lossy())
    ));
    if !env.is_empty() {
        out.push_str("\t<key>EnvironmentVariables</key>\n\t<dict>\n");
        for (k, v) in env {
            out.push_str(&format!(
                "\t\t<key>{}</key>\n\t\t<string>{}</string>\n",
                xml(k),
                xml(v)
            ));
        }
        out.push_str("\t</dict>\n");
    }
    out.push_str("\t<key>RunAtLoad</key>\n\t<true/>\n\t<key>KeepAlive</key>\n\t<true/>\n");
    out.push_str("\t<key>ProcessType</key>\n\t<string>Background</string>\n");
    out.push_str(&format!(
        "\t<key>StandardErrorPath</key>\n\t<string>{}</string>\n",
        xml(&log.to_string_lossy())
    ));
    out.push_str("</dict>\n</plist>\n");
    out
}

/// A systemd word in double quotes: `\`, `"` and newlines escaped, `%` doubled (specifier
/// expansion). With `vars`, `$` is doubled too (`ExecStart` expands `$VAR`; `Environment` does
/// not).
fn quote(s: &str, vars: bool) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '%' => out.push_str("%%"),
            '$' if vars => out.push_str("$$"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn systemd(exe: &Path, env: &[(String, String)]) -> String {
    let mut out = String::from("[Unit]\nDescription=dots link watcher\n\n[Service]\n");
    out.push_str(&format!(
        "ExecStart={} watch\n",
        quote(&exe.to_string_lossy(), true)
    ));
    for (k, v) in env {
        out.push_str(&format!(
            "Environment={}\n",
            quote(&format!("{k}={v}"), false)
        ));
    }
    out.push_str("Restart=on-failure\n\n[Install]\nWantedBy=default.target\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Vec<(String, String)> {
        vec![
            ("HOME".into(), "/home/o".into()),
            ("DOTS_STATE_DIR".into(), "/var/s & <t>".into()),
        ]
    }

    #[test]
    fn launchd_unit_golden() {
        let text = render(
            Manager::Launchd,
            Path::new("/opt/dots bin/dots"),
            &env(),
            Path::new("/home/o/.local/state/dots/logs/watch.log"),
        )
        .unwrap();
        let want = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>dev.dots.watch</string>
	<key>ProgramArguments</key>
	<array>
		<string>/opt/dots bin/dots</string>
		<string>watch</string>
	</array>
	<key>EnvironmentVariables</key>
	<dict>
		<key>HOME</key>
		<string>/home/o</string>
		<key>DOTS_STATE_DIR</key>
		<string>/var/s &amp; &lt;t&gt;</string>
	</dict>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
	<key>ProcessType</key>
	<string>Background</string>
	<key>StandardErrorPath</key>
	<string>/home/o/.local/state/dots/logs/watch.log</string>
</dict>
</plist>
"#;
        assert_eq!(text, want);
    }

    #[test]
    fn systemd_unit_golden() {
        let mut e = env();
        e.push(("X".into(), "a\"b\\c%d$e".into()));
        let text = render(
            Manager::SystemdUser,
            Path::new("/opt/dots bin/dots"),
            &e,
            Path::new("/unused"),
        )
        .unwrap();
        let want = r#"[Unit]
Description=dots link watcher

[Service]
ExecStart="/opt/dots bin/dots" watch
Environment="HOME=/home/o"
Environment="DOTS_STATE_DIR=/var/s & <t>"
Environment="X=a\"b\\c%%d$e"
Restart=on-failure

[Install]
WantedBy=default.target
"#;
        assert_eq!(text, want);
    }

    #[test]
    fn no_unit_for_other_managers() {
        assert!(render(Manager::Brew, Path::new("/d"), &[], Path::new("/l")).is_none());
        assert!(service(Manager::WindowsStartup).is_none());
        let s = service(Manager::Launchd).unwrap();
        assert_eq!(s.handle(), LABEL);
        assert_eq!(s.key(), "@dots:watch");
        assert_eq!(
            service(Manager::SystemdUser).unwrap().handle(),
            "dots-watch.service"
        );
    }
}
