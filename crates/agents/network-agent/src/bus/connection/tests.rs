use super::*;

/// A saved network named `Home`, secured by `key_mgmt`, without its secrets.
fn home(key_mgmt: &str) -> Settings {
    Settings::from([
        (
            "connection".to_owned(),
            PropMap::from([("id".to_owned(), Value::Str("Home".into()))]),
        ),
        (
            "802-11-wireless".to_owned(),
            PropMap::from([("ssid".to_owned(), Value::from(b"Home".to_vec()))]),
        ),
        (
            WIRELESS_SECURITY.to_owned(),
            PropMap::from([("key-mgmt".to_owned(), Value::Str(key_mgmt.into()))]),
        ),
    ])
}

fn ask(kind: RequestKind, retry: bool) -> Result<Request, Refusal> {
    Ok(Request {
        ssid: "Home".into(),
        kind,
        retry,
    })
}

#[test]
fn reads_the_connection() {
    let home = home("wpa-psk");
    assert_eq!(id(&home).as_deref(), Some("Home"));
    assert_eq!(ssid(&home).as_deref(), Some("Home"));
    assert_eq!(key_mgmt(&home).as_deref(), Some("wpa-psk"));
}

#[test]
fn a_connection_without_wifi_reads_as_nothing() {
    let empty = Settings::new();
    assert_eq!(id(&empty), None);
    assert_eq!(ssid(&empty), None);
    assert_eq!(key_mgmt(&empty), None);
}

#[test]
fn an_ssid_that_is_not_utf8_still_reads() {
    let mut connection = home("wpa-psk");
    connection
        .get_mut("802-11-wireless")
        .unwrap()
        .insert("ssid".to_owned(), Value::from(vec![b'C', 0xff]));
    assert_eq!(ssid(&connection).as_deref(), Some("C\u{fffd}"));
}

#[test]
fn each_security_asks_for_its_password() {
    let flags = ALLOW_INTERACTION;
    for (key_mgmt, kind) in [
        ("wpa-psk", RequestKind::Psk),
        ("sae", RequestKind::Sae),
        ("none", RequestKind::Wep),
    ] {
        assert_eq!(
            request(&home(key_mgmt), WIRELESS_SECURITY, flags),
            ask(kind, false),
            "{key_mgmt}"
        );
    }
}

/// `wep-key-type` 1 asks for a key; unset or 2, a key or a passphrase.
#[test]
fn wep_key_type_picks_key_or_passphrase() {
    for (key_type, kind) in [
        (None, RequestKind::Wep),
        (Some(WEP_KEY), RequestKind::WepKey),
        (Some(2), RequestKind::Wep),
    ] {
        let mut connection = home("none");
        if let Some(t) = key_type {
            connection
                .get_mut(WIRELESS_SECURITY)
                .unwrap()
                .insert("wep-key-type".to_owned(), Value::U32(t));
        }
        assert_eq!(
            request(&connection, WIRELESS_SECURITY, ALLOW_INTERACTION),
            ask(kind, false),
            "{key_type:?}"
        );
        assert_eq!(secret_key(&connection, kind), Some("wep-key0"));
    }
}

/// WEP is answered under the key `wep-tx-keyidx` names.
#[test]
fn wep_is_answered_under_the_key_in_use() {
    for (index, key) in [
        (None, Some("wep-key0")),
        (Some(0), Some("wep-key0")),
        (Some(1), Some("wep-key1")),
        (Some(2), Some("wep-key2")),
        (Some(3), Some("wep-key3")),
        (Some(4), None),
    ] {
        let mut connection = home("none");
        if let Some(i) = index {
            connection
                .get_mut(WIRELESS_SECURITY)
                .unwrap()
                .insert("wep-tx-keyidx".to_owned(), Value::U32(i));
        }
        assert_eq!(secret_key(&connection, RequestKind::Wep), key, "{index:?}");
        assert_eq!(
            secret_key(&connection, RequestKind::WepKey),
            key,
            "{index:?}"
        );
    }
}

#[test]
fn wpa_is_answered_as_the_psk() {
    let mut connection = home("wpa-psk");
    connection
        .get_mut(WIRELESS_SECURITY)
        .unwrap()
        .insert("wep-tx-keyidx".to_owned(), Value::U32(2));
    assert_eq!(secret_key(&connection, RequestKind::Psk), Some("psk"));
    assert_eq!(secret_key(&connection, RequestKind::Sae), Some("psk"));
}

/// `nmcli dev wifi connect` asks with 0x5: interaction, user requested.
#[test]
fn a_connection_the_user_started_asks() {
    let flags = ALLOW_INTERACTION | 0x4;
    assert_eq!(
        request(&home("wpa-psk"), WIRELESS_SECURITY, flags),
        ask(RequestKind::Psk, false)
    );
}

#[test]
fn a_wrong_password_asks_again() {
    let flags = ALLOW_INTERACTION | REQUEST_NEW;
    assert_eq!(
        request(&home("sae"), WIRELESS_SECURITY, flags),
        ask(RequestKind::Sae, true)
    );
}

#[test]
fn without_interaction_nothing_is_asked() {
    assert_eq!(
        request(&home("wpa-psk"), WIRELESS_SECURITY, REQUEST_NEW),
        Err(Refusal::NoInteraction)
    );
}

#[test]
fn enterprise_and_open_networks_are_not_supported() {
    for key_mgmt in ["wpa-eap", "wpa-eap-suite-b-192", "ieee8021x", "owe"] {
        assert_eq!(
            request(&home(key_mgmt), WIRELESS_SECURITY, ALLOW_INTERACTION),
            Err(Refusal::Unsupported),
            "{key_mgmt}"
        );
    }
}

#[test]
fn other_settings_are_not_supported() {
    for setting in ["802-1x", "vpn", "gsm"] {
        assert_eq!(
            request(&home("wpa-psk"), setting, ALLOW_INTERACTION),
            Err(Refusal::Unsupported),
            "{setting}"
        );
    }
}

#[test]
fn a_network_without_an_ssid_is_not_supported() {
    let mut connection = home("wpa-psk");
    connection.remove("802-11-wireless");
    assert_eq!(
        request(&connection, WIRELESS_SECURITY, ALLOW_INTERACTION),
        Err(Refusal::Unsupported)
    );
}

#[test]
fn a_network_without_security_is_not_supported() {
    let mut connection = home("wpa-psk");
    connection.remove(WIRELESS_SECURITY);
    assert_eq!(
        request(&connection, WIRELESS_SECURITY, ALLOW_INTERACTION),
        Err(Refusal::Unsupported)
    );
}
