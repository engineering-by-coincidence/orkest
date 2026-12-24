//! Exhaustive unit tests for the text-preserving JSON and JSONC scanner.

use super::json::{
    PathState, any_string, check_container, cut_at, decode_string, is_valid_object,
    object_members_at, replace_strings, string_array_at, string_at, u32_at,
};

#[test]
fn cuts_first_middle_last_and_only_members_in_multiline_layout() {
    let sample =
        "{\n  \"first\": 1,\n  \"middle\": {\n    \"nested\": [1, 2]\n  },\n  \"last\": 3\n}\n";

    let (no_first, names) = cut_at(sample, &[], |k, _| k == "first").unwrap();
    assert_eq!(names, ["first"]);
    assert_eq!(
        no_first,
        "{\n  \"middle\": {\n    \"nested\": [1, 2]\n  },\n  \"last\": 3\n}\n"
    );

    let (no_middle, names) = cut_at(sample, &[], |k, _| k == "middle").unwrap();
    assert_eq!(names, ["middle"]);
    assert_eq!(no_middle, "{\n  \"first\": 1,\n  \"last\": 3\n}\n");

    let (no_last, names) = cut_at(sample, &[], |k, _| k == "last").unwrap();
    assert_eq!(names, ["last"]);
    assert_eq!(
        no_last,
        "{\n  \"first\": 1,\n  \"middle\": {\n    \"nested\": [1, 2]\n  }\n}\n"
    );

    let only = "{\n  \"mcp\": {\n    \"only\": true\n  }\n}";
    let (emptied, names) = cut_at(only, &["mcp"], |k, _| k == "only").unwrap();
    assert_eq!(names, ["only"]);
    assert_eq!(emptied, "{\n  \"mcp\": {}\n}");
}

#[test]
fn cuts_first_middle_last_and_only_elements_in_oneline_and_no_trailing_newline() {
    let arr = r#"{"items": ["first", "middle", "last"]}"#;

    let (no_first, _) = cut_at(arr, &["items"], |_, raw| raw == r#""first""#).unwrap();
    assert_eq!(no_first, r#"{"items": ["middle", "last"]}"#);

    let (no_mid, _) = cut_at(arr, &["items"], |_, raw| raw == r#""middle""#).unwrap();
    assert_eq!(no_mid, r#"{"items": ["first", "last"]}"#);

    let (no_last, _) = cut_at(arr, &["items"], |_, raw| raw == r#""last""#).unwrap();
    assert_eq!(no_last, r#"{"items": ["first", "middle"]}"#);

    let (empty_arr, _) = cut_at(arr, &["items"], |_, _| true).unwrap();
    assert_eq!(empty_arr, r#"{"items": []}"#);

    let padded = r#"{ "a": 1, "b": 2 }"#;
    let (kept_a, _) = cut_at(padded, &[], |k, _| k == "b").unwrap();
    assert_eq!(kept_a, r#"{ "a": 1 }"#);
    let (kept_b, _) = cut_at(padded, &[], |k, _| k == "a").unwrap();
    assert_eq!(kept_b, r#"{ "b": 2 }"#);
}

#[test]
fn preserves_comments_and_trailing_commas_beside_cuts() {
    let jsonc = "{\n  // header comment\n  \"keep\": {\n    \"a\": 1, // inline keep note\n    /* block before drop */\n    \"drop\": 2, // drop note\n  },\n  /* footer */\n}";
    let (after, names) = cut_at(jsonc, &["keep"], |k, _| k == "drop").unwrap();
    assert_eq!(names, ["drop"]);
    assert_eq!(
        after,
        "{\n  // header comment\n  \"keep\": {\n    \"a\": 1 // inline keep note\n    /* block before drop */\n  },\n  /* footer */\n}"
    );
    assert!(is_valid_object(&after));

    let inline_comment = r#"{"drop": 1, /* keep comment */ "stay": 2,}"#;
    let (after_inline, _) = cut_at(inline_comment, &[], |k, _| k == "drop").unwrap();
    assert_eq!(after_inline, r#"{/* keep comment */ "stay": 2,}"#);
    assert!(is_valid_object(&after_inline));
}

#[test]
fn handles_braces_quotes_escapes_umlauts_and_emoji_inside_strings() {
    let tricky = r#"{
  "weird": "a \"quoted\" { [ ] } // not a comment /* nor this */ äöüß 🚀 \uD83D\uDE80",
  "drop": "bye } ] \" //",
  "unicode": "Grüße 👋"
}"#;
    assert_eq!(
        string_at(tricky, &["weird"]).as_deref(),
        Some("a \"quoted\" { [ ] } // not a comment /* nor this */ äöüß 🚀 🚀")
    );
    let (after, _) = cut_at(tricky, &[], |k, _| k == "drop").unwrap();
    assert_eq!(
        after,
        "{\n  \"weird\": \"a \\\"quoted\\\" { [ ] } // not a comment /* nor this */ äöüß 🚀 \\uD83D\\uDE80\",\n  \"unicode\": \"Grüße 👋\"\n}"
    );
    assert_eq!(string_at(&after, &["unicode"]).as_deref(), Some("Grüße 👋"));
}

#[test]
fn reads_arrays_numbers_objects_and_replaces_strings_by_key_and_depth() {
    let doc = r#"{
  "id": "orkest",
  "pid": 4242,
  "tags": ["alpha", "beta\"2", "🚀"],
  "nested": {
    "id": "orkest",
    "mod": "orkest-side"
  }
}"#;
    assert_eq!(u32_at(doc, &["pid"]), Some(4242));
    assert_eq!(
        string_array_at(doc, &["tags"]),
        Some(vec![
            "alpha".to_owned(),
            "beta\"2".to_owned(),
            "🚀".to_owned()
        ])
    );
    assert_eq!(
        decode_string(r#""hello\nworld""#).as_deref(),
        Some("hello\nworld")
    );

    let members = object_members_at(doc, &["nested"]).unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0], ("id".to_owned(), r#""orkest""#));

    assert_eq!(
        any_string(doc, |_, k, v| k == Some("mod") && v == "orkest-side"),
        Some(true)
    );

    let (replaced, changed) = replace_strings(doc, |depth, key, val| match (depth, key, val) {
        (d, Some("id"), "orkest") if d > 0 => Some("ork".to_owned()),
        (_, Some("mod"), "orkest-side") => Some("sheet-side".to_owned()),
        _ => None,
    })
    .unwrap();
    assert_eq!(changed, ["id", "mod"]);
    assert_eq!(string_at(&replaced, &["id"]).as_deref(), Some("orkest"));
    assert_eq!(
        string_at(&replaced, &["nested", "id"]).as_deref(),
        Some("ork")
    );
    assert_eq!(
        string_at(&replaced, &["nested", "mod"]).as_deref(),
        Some("sheet-side")
    );
}

#[test]
fn rejects_missing_paths_and_broken_text() {
    let valid = r#"{"a": {"b": [1, 2]}, "str": "hi"}"#;
    assert_eq!(cut_at(valid, &["missing"], |_, _| true), None);
    assert_eq!(cut_at(valid, &["str"], |_, _| true), None);
    assert_eq!(string_at(valid, &["missing"]), None);
    assert_eq!(string_at(valid, &["a"]), None);
    assert_eq!(string_array_at(valid, &["a", "b"]), None);
    assert_eq!(
        check_container(valid, &["missing"], true),
        PathState::Missing
    );
    assert_eq!(check_container(valid, &["str"], true), PathState::Invalid);
    assert_eq!(check_container(valid, &["a", "b"], false), PathState::Found);

    for broken in [
        "",
        "{",
        r#"{"a": 1,, "b": 2}"#,
        r#"{, "a": 1}"#,
        r#"{"a" 1}"#,
        r#"{"a": "unterminated}"#,
        "{\"a\": \"bad\nescape\"}",
        r#"{"a": "\x20"}"#,
        r#"{"a": 01}"#,
        r#"{"a": 1.} "#,
        r#"{"a": tru}"#,
        r#"{"a": truefalse}"#,
        r#"{"a": 1} trailing"#,
        r#"{"a": 1 /* unclosed comment }"#,
        r#"{"a": "\uD83D"}"#,
    ] {
        assert!(!is_valid_object(broken), "accepted broken input: {broken}");
        assert_eq!(cut_at(broken, &[], |_, _| true), None, "{broken}");
        assert_eq!(replace_strings(broken, |_, _, _| None), None, "{broken}");
    }
}
