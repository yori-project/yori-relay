use super::*;
use clap::Parser;

/// The relay's arguments, as its command line gives them.
#[derive(Parser)]
struct Line {
    #[command(flatten)]
    asked: Asked,
}

fn parsed(arguments: &[&str]) -> Result<Asked, clap::Error> {
    let given = ["yori-relay", "--certificate", "relay.pem", "--key", "relay.key"].iter().chain(arguments);
    Line::try_parse_from(given).map(|line| line.asked)
}

fn timers_of(arguments: &[&str]) -> Timers {
    timers(&parsed(arguments).unwrap())
}

#[test]
fn the_place_grace_given_is_the_relays_and_without_one_it_keeps_its_own() {
    assert_eq!(timers_of(&["--place-grace", "75"]).place_grace, Duration::from_secs(75));
    assert_eq!(timers_of(&[]).place_grace, Timers::default().place_grace);
}

#[test]
fn the_place_grace_is_taken_only_from_twice_the_silence_to_the_most_machines_take() {
    for within in ["60", "600"] {
        assert!(parsed(&["--place-grace", within]).is_ok(), "{within}");
    }
    for outside in ["59", "601"] {
        assert!(parsed(&["--place-grace", outside]).is_err(), "{outside}");
    }
}

#[test]
fn the_home_is_yori_home_as_given_else_dot_yori_in_home() {
    let given = |value: &str| Some(OsString::from(value));
    assert_eq!(home_of(given("/srv/relay"), given("/home/someone")).unwrap(), PathBuf::from("/srv/relay"));
    assert_eq!(home_of(given("/srv/relay"), None).unwrap(), PathBuf::from("/srv/relay"));
    assert_eq!(home_of(None, given("/home/someone")).unwrap(), PathBuf::from("/home/someone/.yori"));
    let why = home_of(None, None).unwrap_err();
    assert_eq!(format!("{why:#}"), "HOME is not set");
}
