//! `cx whoami` e2e.

use crate::harness;

#[test]
#[ignore]
fn whoami() {
    if harness::require_creds("whoami").is_none() {
        return;
    }
    let v = harness::run_ok_json(&["whoami", "-o", "json"]);
    harness::assert_object_with_keys(&v, &["team_id", "team_name"]);
    assert!(v["team_id"].is_i64(), "team_id should be a number: {v}");
    harness::run_ok_nonempty(&["whoami"]);
}
