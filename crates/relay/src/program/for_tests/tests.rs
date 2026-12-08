use super::*;

fn given(started: Option<&str>, timers: Option<&str>, counts: Option<&str>, tcp_at: Option<&str>) -> Given {
    let set = |value: Option<&str>| value.map(OsString::from);
    Given { started: set(started), timers: set(timers), counts: set(counts), tcp_at: set(tcp_at) }
}

fn refused(given: Given) -> Refused {
    ForTests::read(given).expect_err("taken")
}

#[test]
fn without_the_marker_it_takes_none_and_names_each_it_ignored() {
    let read = ForTests::read(given(None, Some("silent_for=5ms"), None, Some("127.0.0.1:1"))).unwrap();
    assert_eq!(read, ForTests::Ignored(vec![TIMERS_VAR, TCP_AT_VAR]));
    assert_eq!(
        read.said(),
        [
            "yori-relay: YORI_RELAY_TEST_TIMERS is for relays tests start only: ignored",
            "yori-relay: YORI_RELAY_TEST_TCP_AT is for relays tests start only: ignored",
        ]
    );
    // Nothing set, nothing said: a person's relay says nothing of tests.
    assert_eq!(ForTests::read(Given::default()).unwrap().said(), Vec::<String>::new());
    // Even what wouldn't parse is only ignored.
    assert_eq!(ForTests::read(given(None, Some("nonsense"), None, None)).unwrap(), ForTests::Ignored(vec![TIMERS_VAR]));
}

#[test]
fn with_the_marker_it_takes_each_and_says_so() {
    let read = ForTests::read(given(
        Some("4182"),
        Some("silent_for=500ms place_grace=300ms"),
        Some("/tmp/t/counts-1"),
        Some("127.0.0.1:4433"),
    ))
    .unwrap();
    let ForTests::Taken(taken) = &read else { panic!("ignored: {read:?}") };
    assert_eq!(taken.starter, 4182);
    assert_eq!(taken.counts, Some(PathBuf::from("/tmp/t/counts-1")));
    assert_eq!(taken.tcp_at, Some("127.0.0.1:4433".parse().unwrap()));
    assert_eq!(
        read.said(),
        ["yori-relay: YORI_RELAY_TEST_STARTED is set (by 4182): this relay takes the settings for tests (for tests \
          only): YORI_RELAY_TEST_TIMERS silent_for=500ms place_grace=300ms; YORI_RELAY_TEST_COUNTS /tmp/t/counts-1; \
          YORI_RELAY_TEST_TCP_AT 127.0.0.1:4433"]
    );
    let alone = ForTests::read(given(Some("7"), None, None, None)).unwrap();
    assert_eq!(
        alone.said(),
        ["yori-relay: YORI_RELAY_TEST_STARTED is set (by 7): this relay takes the settings for tests (for tests only)"]
    );
}

#[test]
fn each_timer_sets_its_own_field_and_no_other() {
    let every = "proved_within=1ms accepted_within=2ms silent_for=3ms place_grace=4ms refused_within=5ms \
                 reread_every=6ms count_every=7ms";
    let ForTests::Taken(taken) = ForTests::read(given(Some("1"), Some(every), None, None)).unwrap() else {
        panic!("ignored")
    };
    let Timers { proved_within, accepted_within, silent_for, place_grace, refused_within, reread_every, count_every } =
        taken.timers(Timers::default());
    let ms = Duration::from_millis;
    assert_eq!(
        [proved_within, accepted_within, silent_for, place_grace, refused_within, reread_every, count_every],
        [ms(1), ms(2), ms(3), ms(4), ms(5), ms(6), ms(7)]
    );
    // One not named keeps what it had; `place_grace` has no floor here.
    let ForTests::Taken(taken) = ForTests::read(given(Some("1"), Some("place_grace=300ms"), None, None)).unwrap()
    else {
        panic!("ignored")
    };
    let timers = taken.timers(Timers::default());
    assert_eq!(timers.place_grace, ms(300));
    assert_eq!(timers.silent_for, Timers::default().silent_for);
}

#[test]
fn a_setting_that_does_not_parse_is_refused_naming_it_and_why() {
    let cases = [
        (given(Some("me"), None, None, None), STARTED_VAR, "isn't a process id"),
        (given(Some("0"), None, None, None), STARTED_VAR, "isn't a process id"),
        (given(Some("1"), Some("silent_fr=5ms"), None, None), TIMERS_VAR, "isn't a timer of the relay's"),
        (given(Some("1"), Some("silent_for=5"), None, None), TIMERS_VAR, "isn't milliseconds"),
        (given(Some("1"), Some("silent_for=5s"), None, None), TIMERS_VAR, "isn't milliseconds"),
        (given(Some("1"), Some("silent_for=0ms"), None, None), TIMERS_VAR, "isn't milliseconds"),
        (given(Some("1"), Some("silent_for"), None, None), TIMERS_VAR, "isn't name=<n>ms"),
        (given(Some("1"), Some("count_every=1ms count_every=2ms"), None, None), TIMERS_VAR, "named twice"),
        (given(Some("1"), None, Some("tmp/counts"), None), COUNTS_VAR, "isn't an absolute path"),
        (given(Some("1"), None, None, Some("127.0.0.1:0")), TCP_AT_VAR, "its port is 0"),
        (given(Some("1"), None, None, Some("localhost:443")), TCP_AT_VAR, "isn't an address and port"),
    ];
    for (given, var, why) in cases {
        let refused = refused(given);
        assert_eq!(refused.var, var, "{refused}");
        assert!(refused.why.contains(why), "{refused}");
        assert!(refused.to_string().starts_with(&format!("{var} \"")), "{refused}");
    }
}

#[test]
fn a_counts_folder_too_long_for_its_socket_is_refused() {
    let most = unix_socket_path_most();
    let fits = format!("/{}", "f".repeat(most - 1 - "/counts.sock".len()));
    assert!(ForTests::read(given(Some("1"), None, Some(&fits), None)).is_ok(), "{} bytes", fits.len());
    let over = format!("{fits}g");
    assert!(refused(given(Some("1"), None, Some(&over), None)).why.contains("longer than a Unix socket's path"));
}
