//! What a phone asks about its alerts (`phone-push`): the options of the owner's Firebase project, and where they go.

use super::Places;
use super::attachments::Refusal;
use crate::config::load;
use crate::ids::is_opaque;
use crate::phones;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The installation to send to. `Some(None)` wants no alert, `None` changes nothing.
    #[serde(default, deserialize_with = "given")]
    fid: Option<Option<String>>,
}

fn given<'de, D: Deserializer<'de>>(fid: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(fid).map(Some)
}

/// Without `[firebase]` the phone gets no option, and takes no alert any more.
pub(super) fn answer(places: &Places, phone: &str, params: Value) -> Result<Value, Refusal> {
    let asked: Asked =
        serde_json::from_value(params).map_err(|error| ("invalid", error.to_string()))?;
    if asked.fid.iter().flatten().any(|fid| !is_opaque(fid, 256)) {
        let why = "fid is 1 to 256 printable ASCII characters without a space";
        return Err(("invalid", why.into()));
    }
    let firebase = load::firebase(&places.config)
        .map_err(|_| ("error", "this host cannot read its fleet.toml".to_string()))?;
    let fid = match &firebase {
        Some(_) => asked.fid,
        None => Some(None),
    };
    if let Some(fid) = fid {
        phones::send_alerts(&places.data, phone, fid.as_deref()).map_err(|why| ("error", why))?;
    }
    let options = firebase.map(|firebase| {
        json!({
            "project": firebase.project,
            "sender": firebase.sender,
            "app": firebase.app,
            "key": firebase.key,
        })
    });
    Ok(json!({ "firebase": options }))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ID, host};
    use super::*;
    use crate::phones::{Phone, State, keep, read};
    use std::fs;

    const TABLET: &str = "ba9876543210";

    /// A host with two paired phones that take alerts, and `section` in its `fleet.toml`.
    fn alerting(section: &str) -> (tempfile::TempDir, Places) {
        let (dir, places) = host();
        let phone = |id: &str| Phone {
            id: id.into(),
            name: "a".into(),
            state: State::Paired,
            at: String::new(),
            fid: Some(format!("fid-of-{id}")),
        };
        keep(&places.data, &[phone(ID), phone(TABLET)]).expect("phones");
        let services = places.config.join("services.json");
        let client = |package: &str, key: &str| {
            json!({
                "client_info": {
                    "mobilesdk_app_id": format!("app-with-{key}"),
                    "android_client_info": {"package_name": package},
                },
                "api_key": [{"current_key": key}],
            })
        };
        let file = json!({
            "project_info": {"project_id": "owner-alerts", "project_number": "123456789012"},
            "client": [client("com.example.other", "a"), client("com.tonours.fleet.desktop", "b")],
        });
        fs::create_dir_all(&places.config).expect("folder");
        fs::write(&services, file.to_string()).expect("services");
        let toml = [PLAIN, section].concat();
        let toml = toml.replace("FILE", &services.to_string_lossy());
        fs::write(places.config.join("fleet.toml"), toml).expect("fleet.toml");
        (dir, places)
    }

    fn addresses(places: &Places) -> Vec<Option<String>> {
        let phones = read(&places.data).expect("phones");
        phones.into_iter().map(|phone| phone.fid).collect()
    }

    const PLAIN: &str =
        "timezone = \"UTC\"\n[binaries]\nherdr = \"/usr/bin/true\"\nclaude = \"/usr/bin/true\"\n";
    const FIREBASE: &str = "[firebase]\ngoogle_services = \"FILE\"\n";

    #[test]
    fn a_phone_gets_the_options_and_says_where_its_alerts_go() {
        let (_dir, places) = alerting(FIREBASE);
        let options = json!({"firebase": {
            "project": "owner-alerts",
            "sender": "123456789012",
            "app": "app-with-b",
            "key": "b",
        }});
        let tablet = Some(format!("fid-of-{TABLET}"));
        for (params, expected) in [
            (json!({}), Some(format!("fid-of-{ID}"))),
            (json!({"fid": "!~"}), Some("!~".into())),
            (json!({"fid": "a".repeat(256)}), Some("a".repeat(256))),
            (json!({}), Some("a".repeat(256))),
            (json!({"fid": null}), None),
            (json!({}), None),
        ] {
            assert_eq!(answer(&places, ID, params.clone()).as_ref(), Ok(&options));
            assert_eq!(addresses(&places), [expected, tablet.clone()], "{params}");
        }
    }

    #[test]
    fn what_a_phone_may_not_say_changes_nothing() {
        let (_dir, places) = alerting(FIREBASE);
        let before = addresses(&places);
        for params in [
            json!({"fid": ""}),
            json!({"fid": "a b"}),
            json!({"fid": "a\n"}),
            json!({"fid": "é"}),
            json!({"fid": "a".repeat(257)}),
            json!({"fid": 1}),
            json!({"fid": "a", "phone": TABLET}),
            json!({"token": "a"}),
            json!("a"),
        ] {
            let refused = answer(&places, ID, params.clone()).expect_err("a refusal");
            assert_eq!(refused.0, "invalid", "{params}");
        }
        assert_eq!(addresses(&places), before);

        fs::write(places.config.join("fleet.toml"), "[firebase\nsecret").expect("fleet.toml");
        for params in [json!({}), json!({"fid": "a"}), json!({"fid": null})] {
            let failed = answer(&places, ID, params).expect_err("a failure");
            let why = "this host cannot read its fleet.toml".to_string();
            assert_eq!(failed, ("error", why));
        }
        assert_eq!(addresses(&places), before);
    }

    #[test]
    fn without_a_project_a_phone_takes_no_alert() {
        for params in [json!({}), json!({"fid": "a"}), json!({"fid": null})] {
            let (_dir, places) = alerting("");
            let answered = answer(&places, ID, params.clone());
            assert_eq!(answered, Ok(json!({"firebase": null})));
            let left = [None, Some(format!("fid-of-{TABLET}"))];
            assert_eq!(addresses(&places), left, "{params}");
        }
    }
}
