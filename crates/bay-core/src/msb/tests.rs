use super::census;

#[test]
fn missing_requires_successful_unambiguous_exact_name_census() {
    let name = "bay-test";
    for invalid in [
        "null",
        "{}",
        "[] trailing",
        r#"[{"name":"bay-test","status":"Starting"}]"#,
        r#"[{"name":"bay-test","status":"Crashed"}]"#,
        r#"[{"name":"bay-test"}]"#,
        r#"[{"name":"","status":"Running"}]"#,
        r#"[{"name":"bay-test","status":"Running"},{"name":"bay-test","status":"Stopped"}]"#,
    ] {
        assert!(
            census(invalid.as_bytes(), name).is_err(),
            "accepted {invalid}"
        );
    }
    let valid =
        br#"[{"name":"bay-test-extra","status":"Running"},{"name":"bay-2","status":"Stopped"}]"#;
    assert_eq!(census(valid, name).unwrap(), "missing");
    assert_eq!(census(valid, "bay-2").unwrap(), "stopped");
    assert_eq!(census(valid, "bay-test-extra").unwrap(), "running");
}
