mod common;

use common::clock::skip_to_deadline;
use common::database::open_storage;
use common::{temp_dir, text};
use fleet::platform::notify::Sender;
use fleet::runtime::hc::{HcOptions, create_hc};
use fleet::runtime::herdr::{HerdrCli, HerdrOptions, create_herdr};
use fleet::runtime::{PaneRuntime, Sound};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

fn recorder(root: &Path, name: &str, exit: i32) -> PathBuf {
    let binary = root.join(name);
    fs::write(
        &binary,
        format!("#!/bin/sh\nprintf '%s\\0' \"$@\" > \"$0.log\"\nexit {exit}\n"),
    )
    .expect("write recorder");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod");
    binary
}

fn refuses_links(root: &Path, name: &str) -> PathBuf {
    let binary = root.join(name);
    fs::write(
        &binary,
        "#!/bin/sh\nprintf '%s\\n' \"$#\" >> \"$0.attempts\"\n[ \"$#\" -eq 5 ] && exit 2\nprintf '%s\\0' \"$@\" > \"$0.log\"\nexit 0\n",
    )
    .expect("write link-refusing helper");
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).expect("chmod");
    binary
}

fn calls(binary: &Path) -> Vec<String> {
    let bytes = fs::read(binary.with_extension("log")).unwrap_or_default();
    bytes
        .strip_suffix(&[0])
        .unwrap_or(&bytes)
        .split(|byte| *byte == 0)
        .filter(|_| !bytes.is_empty())
        .map(|arg| String::from_utf8(arg.to_vec()).expect("UTF-8 argument"))
        .collect()
}

fn cli_adapter(legacy: &Path) -> HerdrCli {
    create_herdr(HerdrOptions {
        binary: text(legacy),
        session: Some("test-session".to_string()),
        ..HerdrOptions::default()
    })
}

fn adapter(hc: bool, legacy: &Path, native: PathBuf) -> Rc<dyn PaneRuntime> {
    with_sender(hc, legacy, Sender::Helper(native))
}

fn with_sender(hc: bool, legacy: &Path, sender: Sender) -> Rc<dyn PaneRuntime> {
    if hc {
        let herdr = create_hc(HcOptions {
            binary: "/missing-hc".to_string(),
            notifier: text(legacy),
            ..HcOptions::default()
        });
        Rc::new(herdr.with_native_notifier(sender))
    } else {
        Rc::new(cli_adapter(legacy).with_native_notifier(sender))
    }
}

#[tokio::test(flavor = "current_thread")]
async fn native_sender_precedes_both_runtimes_and_preserves_utf8_and_literal_arguments() {
    for hc in [false, true] {
        let root = temp_dir();
        let native = recorder(root.path(), "native", 0);
        let legacy = recorder(root.path(), "legacy", 0);
        let herdr = adapter(hc, &legacy, native.clone());
        let body = "-[équipe] \"quoted\"\n$(touch /never) `literal`";
        for (sound, expected) in [(Sound::Request, "request"), (Sound::Done, "done")] {
            herdr
                .notification_show("fleet: Review é · sujet", body, sound)
                .await
                .expect("native send");
            assert_eq!(calls(&native), ["Review é · sujet", "", body, expected]);
        }
        assert!(
            calls(&legacy).is_empty(),
            "legacy must not send a duplicate"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn only_explicit_no_delivery_results_fall_back_to_the_unchanged_legacy_payload() {
    for hc in [false, true] {
        for exit in [3, 5] {
            let root = temp_dir();
            let native = recorder(root.path(), "native", exit);
            let legacy = recorder(root.path(), "legacy", 0);
            let herdr = adapter(hc, &legacy, native);
            herdr
                .notification_show("fleet: CI failed", "-body\nnext", Sound::Request)
                .await
                .expect("fallback");
            let args = calls(&legacy);
            if hc {
                assert_eq!(&args[7..], ["fleet: CI failed", "-body\nnext", "Glass"]);
            } else {
                assert_eq!(
                    args,
                    [
                        "--session",
                        "test-session",
                        "notification",
                        "show",
                        "fleet: CI failed",
                        "--body",
                        " -body\nnext",
                        "--sound",
                        "request"
                    ]
                );
            }
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn failures_and_missing_helpers_are_reported_without_a_second_sender() {
    for exit in [1, 2, 4, 6] {
        let root = temp_dir();
        let native = recorder(root.path(), "native", exit);
        let legacy = recorder(root.path(), "legacy", 0);
        let herdr = adapter(false, &legacy, native);
        assert_eq!(
            herdr
                .notification_show("fleet: update", "body", Sound::Done)
                .await
                .expect_err("failure")
                .code,
            "notification_failed"
        );
        assert!(calls(&legacy).is_empty());
    }
    let root = temp_dir();
    let legacy = recorder(root.path(), "legacy", 0);
    let missing = root.path().join("missing");
    for hc in [true, false] {
        let declined = recorder(root.path(), "declined", 3);
        for runtime in [
            adapter(hc, &legacy, missing.clone()),
            adapter(hc, &missing, declined),
        ] {
            let error = runtime
                .notification_show("title", "body", Sound::Done)
                .await
                .unwrap_err();
            assert_eq!(error.code, "notification_not_started");
        }
    }
    assert!(calls(&legacy).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_link_the_helper_refuses_is_dropped_and_the_banner_still_shows() {
    for hc in [false, true] {
        let root = temp_dir();
        let native = refuses_links(root.path(), "native");
        let legacy = recorder(root.path(), "legacy", 0);
        let herdr = adapter(hc, &legacy, native.clone());
        herdr
            .notification_show_with_heading(
                "fleet: update",
                "body",
                Sound::Done,
                Some(("Review", "subject")),
                Some("https://exa mple/pull/1"),
            )
            .await
            .expect("banner without the refused link");
        assert_eq!(
            fs::read_to_string(native.with_extension("attempts")).expect("attempts"),
            "5\n4\n"
        );
        assert_eq!(calls(&native), ["Review", "subject", "body", "done"]);
        assert!(calls(&legacy).is_empty());

        let refusing = recorder(root.path(), "refusing", 2);
        let herdr = adapter(hc, &legacy, refusing);
        assert_eq!(
            herdr
                .notification_show_with_heading(
                    "fleet: update",
                    "body",
                    Sound::Done,
                    Some(("Review", "subject")),
                    Some("https://example.com/pull/1"),
                )
                .await
                .expect_err("refused twice")
                .code,
            "notification_failed"
        );
        assert!(calls(&legacy).is_empty());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn notify_send_gets_a_literal_body_with_the_heading_and_the_link_on_both_runtimes() {
    for hc in [false, true] {
        let root = temp_dir();
        let sender = recorder(root.path(), "notify-send", 0);
        let legacy = recorder(root.path(), "legacy", 0);
        let herdr = with_sender(hc, &legacy, Sender::NotifySend(sender.clone()));
        herdr
            .notification_show_with_heading(
                "fleet: update",
                "-a\\nb <b>&\nend",
                Sound::Request,
                Some(("-Review é", "équipe · sujet")),
                Some("https://example.com/pull/1?a=1&b=2"),
            )
            .await
            .expect("sent");
        assert_eq!(
            calls(&sender),
            [
                "--app-name=Fleet",
                "--hint=string:sound-name:message-new-instant",
                "--",
                "-Review é",
                "équipe · sujet\n-a\\\\nb &lt;b&gt;&amp;\nend\nhttps://example.com/pull/1?a=1&amp;b=2",
            ]
        );
        herdr
            .notification_show("fleet: CI failed", "body", Sound::Done)
            .await
            .expect("sent");
        assert_eq!(
            calls(&sender)[1..],
            [
                "--hint=string:sound-name:complete",
                "--",
                "CI failed",
                "body"
            ]
        );
        assert!(calls(&legacy).is_empty());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_notify_send_that_fails_is_reported_without_a_second_sender() {
    for hc in [false, true] {
        for exit in [1, 2, 3, 5] {
            let root = temp_dir();
            let sender = recorder(root.path(), "notify-send", exit);
            let legacy = recorder(root.path(), "legacy", 0);
            let error = with_sender(hc, &legacy, Sender::NotifySend(sender))
                .notification_show("title", "body", Sound::Done)
                .await
                .expect_err("failure");
            assert_eq!(error.code, "notification_failed");
            assert!(calls(&legacy).is_empty());
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_notify_send_that_finds_no_desktop_leaves_the_notification_to_a_later_try() {
    for reason in [
        "GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.Notifications was not provided by any .service files",
        "Could not connect: No such file or directory",
        "Cannot autolaunch D-Bus without X11 $DISPLAY",
        "The given address is empty",
        "Error calling StartServiceByName for org.freedesktop.Notifications: GDBus.Error:org.freedesktop.DBus.Error.Spawn.ChildExited: Process exited with status 1",
    ] {
        let root = temp_dir();
        let sender = recorder(root.path(), "notify-send", 1);
        fs::write(
            &sender,
            format!("#!/bin/sh\necho 'Failed to show notification: {reason}' >&2\nexit 1\n"),
        )
        .expect("no server");
        let error = with_sender(
            true,
            &root.path().join("legacy"),
            Sender::NotifySend(sender),
        )
        .notification_show("title", "body", Sound::Done)
        .await
        .expect_err("not shown");
        assert_eq!(error.code, "notification_not_started", "{reason}");
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "current_thread")]
async fn hc_without_a_sender_runs_notify_send_and_never_osascript() {
    let root = temp_dir();
    let notifier = recorder(root.path(), "notifier", 0);
    let hc = |notifier: &Path| {
        create_hc(HcOptions {
            binary: "/missing-hc".to_string(),
            notifier: text(notifier),
            ..HcOptions::default()
        })
    };
    PaneRuntime::notification_show(&hc(&notifier), "fleet: title", "body", Sound::Done)
        .await
        .expect("sent");
    assert_eq!(calls(&notifier)[2..], ["--", "title", "body"]);
    let missing = hc(&root.path().join("missing"));
    let error = PaneRuntime::notification_show(&missing, "title", "body", Sound::Done)
        .await
        .expect_err("not installed");
    assert_eq!(error.code, "notification_not_started");
}

#[tokio::test(flavor = "current_thread")]
async fn native_deadline_does_not_replay_an_ambiguous_send() {
    let root = temp_dir();
    let native = recorder(root.path(), "native", 0);
    fs::write(&native, "#!/bin/sh\n: > \"$0.begun\"\nexec sleep 30\n").expect("slow helper");
    let begun = root.path().join("native.begun");
    let legacy = recorder(root.path(), "legacy", 0);
    let herdr = adapter(false, &legacy, native);
    let shown = herdr.notification_show("title", "body", Sound::Done);
    let error = skip_to_deadline(shown, || begun.exists())
        .await
        .expect_err("deadline");
    assert_eq!(error.code, "timeout");
    assert!(calls(&legacy).is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn embedded_bundle_keeps_its_signature_icon_sounds_and_literal_payload_after_installation() {
    use std::process::Command;
    let root = temp_dir();
    let data_dir = root.path().join("Application Support/fleet");
    let Some(Sender::Helper(binary)) =
        fleet::platform::notify::install(&data_dir).expect("install")
    else {
        panic!("macOS has its own helper");
    };
    let bundle = data_dir.join("Fleet.app");
    let before = fs::metadata(&binary)
        .expect("metadata")
        .modified()
        .expect("mtime");
    fleet::platform::notify::install(&data_dir).expect("unchanged install");
    assert_eq!(
        fs::metadata(&binary)
            .expect("metadata")
            .modified()
            .expect("mtime"),
        before
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&bundle)
            .status()
            .expect("codesign")
            .success()
    );
    let resources = bundle.join("Contents/Resources");
    for sound in ["Glass.aiff", "Hero.aiff"] {
        assert_eq!(
            fs::read(resources.join(sound)).expect("bundled sound"),
            fs::read(Path::new("/System/Library/Sounds").join(sound)).expect("system sound")
        );
    }
    fs::write(resources.join("Glass.aiff"), "interrupted old installation")
        .expect("damage resource");
    fleet::platform::notify::install(&data_dir).expect("repair signed bundle");
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(&bundle)
            .status()
            .expect("repaired signature")
            .success()
    );
    let iconset = root.path().join("check.iconset");
    assert!(
        Command::new("/usr/bin/iconutil")
            .args(["--convert", "iconset", "--output"])
            .arg(&iconset)
            .arg(resources.join("fleet.icns"))
            .status()
            .expect("iconutil")
            .success()
    );
    let result = Command::new(&binary)
        .args([
            "--validate",
            "Question for you",
            "équipe · sujet",
            "-body\n\"literal\"",
            "request",
        ])
        .output()
        .expect("validate helper without permission request");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&result.stdout).expect("payload");
    assert_eq!(
        value,
        serde_json::json!({"title":"Question for you","subtitle":"équipe · sujet","body":"-body\n\"literal\"","sound":"Glass.aiff"})
    );
    let linked = Command::new(&binary)
        .args([
            "--validate",
            "t",
            "s",
            "b",
            "done",
            "https://github.com/o/r/pull/7",
        ])
        .output()
        .expect("validate a link");
    assert!(linked.status.success());
    let value: serde_json::Value = serde_json::from_slice(&linked.stdout).expect("linked payload");
    assert_eq!(value["url"], "https://github.com/o/r/pull/7");
    for (sound, link) in [
        ("invalid", None),
        ("done", Some("http://github.com/o/r/pull/7")),
        ("done", Some("file:///etc/passwd")),
        ("done", Some("https://")),
        ("done", Some("")),
    ] {
        let invalid = Command::new(&binary)
            .args(["--validate", "t", "s", "b", sound])
            .args(link)
            .status()
            .expect("invalid payload");
        assert_eq!(invalid.code(), Some(2), "{sound} {link:?}");
    }
    assert_eq!(
        fs::metadata(&binary)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
}

#[tokio::test(flavor = "current_thread")]
async fn expected_permission_fallback_is_healthy_while_service_rejection_remains_a_failure() {
    let root = temp_dir();
    let storage = open_storage(root.path().join("health.sqlite")).expect("storage");
    let at = 1_794_830_400_000;
    let health =
        fleet::health::Recorder::new(std::rc::Rc::new(|_| {}), std::rc::Rc::new(move || at));
    storage
        .set_health_recorder(health.clone())
        .expect("recorder");
    for exit in [3, 5] {
        let native = recorder(root.path(), "native", exit);
        let legacy = recorder(root.path(), "legacy", 0);
        let herdr: Rc<dyn PaneRuntime> = Rc::new(
            cli_adapter(&legacy)
                .with_native_notifier(Sender::Helper(native))
                .with_health(health.clone()),
        );
        herdr
            .notification_show("title", "body", Sound::Request)
            .await
            .expect("fallback");
    }
    let metrics = storage
        .metrics(
            &fleet::time::iso_string(at),
            &fleet::time::iso_string(at + 1),
        )
        .expect("metrics")
        .0;
    assert_eq!(metrics["health"]["command"]["native"]["calls"], 2);
    assert_eq!(metrics["health"]["command"]["native"]["ok"], 1);
    assert_eq!(metrics["health"]["command"]["native"]["failed"], 1);
    assert_eq!(metrics["health"]["command"]["legacy"]["ok"], 2);
}
