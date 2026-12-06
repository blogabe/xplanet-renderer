use xplanet_renderer::{
    clock::SceneTime,
    orbit_elements::{read_omm, read_tle, selector_id},
    projection::Rounding,
};

const HEADER: &str = "OBJECT_NAME,NORAD_CAT_ID,EPOCH,MEAN_MOTION,ECCENTRICITY,INCLINATION,RA_OF_ASC_NODE,ARG_OF_PERICENTER,MEAN_ANOMALY,BSTAR,MEAN_MOTION_DOT,MEAN_MOTION_DDOT";
const ISS: &str = "ISS (ZARYA)\n1 25544U 98067A   04005.51955591  .00019728  00000-0  19085-3 0  9701\n2 25544  51.6297  78.4979 0006431 344.6528 119.5204 15.66405360292643";
const GEO: &str = "Synthetic GEO\n1 A0000U 14001A   24060.00000000  .00000000  00000-0  00000-0 0  9998\n2 A0000   3.4000  30.2000 0001200 119.1000 225.3000  1.00270000    12";
const ISS_CSV: &str = r#""Long object name, with ""a quote""",25544,2004-01-05T12:28:09.630624Z,15.66405360,0.0006431,51.6297,78.4979,344.6528,119.5204,0.00019085,0.00019728,0"#;

#[test]
fn alpha5_and_legacy_epochs_keep_all_elements() {
    let both = format!("{ISS}\r\n{GEO}")
        .replace("\n", "\r\n")
        .replace("\r\r\n", "\r\n");
    let cat = read_tle(both.as_bytes()).unwrap();
    assert!(cat.diagnostics.is_empty(), "{:?}", cat.diagnostics);
    let [iss, geo] = cat.records.as_slice() else {
        panic!("expected two records")
    };
    assert_eq!(iss.id, 25544);
    assert_eq!(geo.id, 100000);
    assert_eq!(iss.mean_motion, 15.66405360);
    assert_eq!(
        geo.epoch,
        "20240229".parse::<SceneTime>().unwrap().julian_day()
    );
    let csv = read_omm(
        format!("\u{feff}{HEADER}\r\n{ISS_CSV}").as_bytes(),
        Rounding::Shipping,
    )
    .unwrap();
    assert!(csv.diagnostics.is_empty(), "{:?}", csv.diagnostics);
    let omm = &csv.records[0];
    assert_eq!(omm.name, "Long object name, with \"a quote\"");
    assert_eq!(omm.epoch, iss.epoch);
    assert_eq!(omm.bstar, iss.bstar);
    assert_eq!(omm.mean_motion, iss.mean_motion);
    assert_eq!(omm.eccentricity, iss.eccentricity);
}

#[test]
fn rejects_bad_rows_without_poisoning_the_next_record() {
    let too_long = "x".repeat(9200);
    let invalid_epoch = ISS_CSV.replace("2004-01-05T12:28:09.630624Z", "2100-02-29T00:00:00");
    let invalid_id = ISS_CSV.replace(",25544,", ",1234567890,");
    let precise = ISS_CSV
        .replace(",25544,", ",999999999,")
        .replace("2004-01-05T12:28:09.630624Z", "2100-03-01T00:00:00.125");
    let csv = format!(
        "{HEADER}\n{too_long}\n{invalid_epoch}\n{invalid_id}\n{ISS_CSV}\n{ISS_CSV}\n{precise}"
    );
    let parsed = read_omm(csv.as_bytes(), Rounding::Shipping).unwrap();
    assert_eq!(
        parsed.records.iter().map(|r| r.id).collect::<Vec<_>>(),
        [25544, 999999999]
    );
    assert_eq!(
        parsed
            .diagnostics
            .iter()
            .map(|r| r.line)
            .collect::<Vec<_>>(),
        [2, 3, 4, 6]
    );
    let start = "21000301".parse::<SceneTime>().unwrap().julian_day();
    assert!(((parsed.records[1].epoch - start) * 86400.0 - 0.125).abs() < 0.0001);
    assert_eq!(selector_id("+999999999"), Some(999999999));
    assert_eq!(selector_id("+0"), None);
    assert_eq!(selector_id("A0000"), None);
}

#[test]
fn checksums_and_unpaired_records_are_reported() {
    let lines = format!("{ISS}\n{GEO}").replacen("0  9701", "0  9702", 1);
    let parsed = read_tle(lines.as_bytes()).unwrap();
    assert_eq!(parsed.records[0].id, 100000);
    assert_eq!(parsed.diagnostics[0].line, 2);
    assert_eq!(parsed.diagnostics[0].message, "Bad TLE data");
}
