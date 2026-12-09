use super::*;

const LIST: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  yori-linux-x86_64\n\
                    bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *yori-macos-aarch64\n";

/// A stand-in key: its secret half, and its public half as a check takes it.
fn pair() -> (minisign::SecretKey, minisign_verify::PublicKey) {
    let pair = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
    let public = minisign_verify::PublicKey::decode(&pair.pk.to_box().unwrap().into_string()).unwrap();
    (pair.sk, public)
}

fn signed(secret: &minisign::SecretKey, comment: &str) -> String {
    minisign::sign(None, secret, LIST.as_bytes(), Some(comment), None).unwrap().into_string()
}

/// Release `version` of Yori.
fn yori(version: &str) -> Release<'static> {
    Release { program: &YORI, version: version.to_string() }
}

#[test]
fn a_list_signed_by_the_key_as_the_version_of_yori_is_read() {
    let (secret, key) = pair();
    let list = checked(&key, &yori("0.4.38"), LIST.as_bytes(), &signed(&secret, "yori 0.4.38 c0ffee")).unwrap();
    assert_eq!(list[1], ("b".repeat(64), "yori-macos-aarch64".to_string()));
}

#[test]
fn another_key_another_version_or_another_program_is_refused() {
    let (secret, key) = pair();
    let (other, _) = pair();
    let refused = |key, signature: String| {
        format!("{:#}", checked(key, &yori("0.4.38"), LIST.as_bytes(), &signature).unwrap_err())
    };
    assert!(refused(&key, signed(&other, "yori 0.4.38 c0ffee")).contains("isn't signed by the release key"));
    assert!(refused(&key, signed(&secret, "yori 0.4.37 c0ffee")).contains("not as release 0.4.38 of yori"));
    assert!(refused(&key, signed(&secret, "yori-relay 0.4.38 c0ffee")).contains("not as release 0.4.38 of yori"));
    let changed = LIST.replace('a', "c");
    let why = checked(&key, &yori("0.4.38"), changed.as_bytes(), &signed(&secret, "yori 0.4.38 c0ffee")).unwrap_err();
    assert!(format!("{why:#}").contains("isn't signed by the release key"));
}

#[test]
fn its_copy_of_the_release_key_is_yori_releases_own() {
    release_key().unwrap();
}

#[test]
fn a_releases_files_are_fetched_from_the_joint_releases_of_the_apps_repository() {
    let joint = "https://github.com/yori-project/yori/releases";
    assert_eq!(address(&YORI, &Which::Latest, SIGNATURE), format!("{joint}/latest/download/SHA256SUMS.minisig"));
    let named = Which::Version("0.1.0".into());
    assert_eq!(address(&YORI, &named, "yori-linux-x86_64"), format!("{joint}/download/v0.1.0/yori-linux-x86_64"));
}

#[test]
fn a_relay_release_is_fetched_from_the_relays_repository_and_signed_as_yori_relay() {
    let relays = "https://github.com/yori-project/yori-relay/releases";
    let named = Which::Version("0.1.0".into());
    let build = "yori-relay-linux-x86_64";
    assert_eq!(address(&RELAY, &named, build), format!("{relays}/download/v0.1.0/{build}"));
    let (secret, key) = pair();
    let relay = Release { program: &RELAY, version: "0.1.0".to_string() };
    assert!(checked(&key, &relay, LIST.as_bytes(), &signed(&secret, "yori-relay 0.1.0 c0ffee")).is_ok());
    let yoris = checked(&key, &relay, LIST.as_bytes(), &signed(&secret, "yori 0.1.0 c0ffee")).unwrap_err();
    assert!(format!("{yoris:#}").contains("not as release 0.1.0 of yori-relay"), "{yoris:#}");
}
