use xplanet_renderer::clock::SceneTime;

fn day(s: &str) -> f64 {
    s.parse::<SceneTime>().unwrap().julian_day()
}

#[test]
fn standard_julian_epochs() {
    assert_eq!(day("20000101.120000"), 2451545.0);
    assert_eq!(day("19700101"), 2440587.5);
    assert_eq!(day("19000301") - day("19000228"), 1.0);
    assert_eq!(day("19000101"), 2415020.5);
    assert_eq!(day("-47120101.120000"), 0.0);
}

#[test]
fn civil_calendar_and_legacy_short_clock() {
    assert_eq!(day("15821015") - day("15821004"), 1.0);
    assert_eq!(day("15821005"), day("15821015")); // Legacy acceptance of gap dates.
    assert_eq!(day("20000101.1"), day("20000101.000001"));
    assert_eq!(day("20000101.1234"), day("20000101.001234"));
    for valid in ["15000229", "16000229", "20000229", "00000229", "-00040229"] {
        assert!(valid.parse::<SceneTime>().is_ok(), "{valid}");
    }
}

#[test]
fn rejects_the_same_classes_of_invalid_fields() {
    for invalid in [
        "",
        "-",
        "2026124",
        "+20000101",
        "2000é0101",
        "2000.0101",
        "20000101.",
        "20000101.0000000",
        "20000101.1.0",
        "20000101.１２",
        "20000101.240000",
        "20000101.006000",
        "20000101.000060",
        "20000001",
        "20001301",
        "20000100",
        "20000431",
        "19000229",
    ] {
        assert!(invalid.parse::<SceneTime>().is_err(), "{invalid}");
    }
}

#[test]
fn unix_second_constructor_matches_explicit_utc_date() {
    for (seconds, expected) in [
        (0, "19700101"),
        (59, "19700101.000059"),
        (951_827_696, "20000229.123456"),
        (1_700_000_000, "20231114.221320"),
        (253_402_300_799, "99991231.235959"),
    ] {
        let date = SceneTime::from_unix_seconds(seconds).unwrap();
        assert_eq!(date, julian_date(expected));
        assert_eq!(date.unix_seconds(), seconds);
    }
}

fn julian_date(date: &str) -> SceneTime {
    date.parse().unwrap()
}
