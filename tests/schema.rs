#![cfg(feature = "schema")]

use fh_data::schema::{validate_schema, JsonSchemaMapping, Schema, SchemaKind};
use fh_data::*;
use std::collections::HashSet;

fn obj<F: FnOnce(&mut DocBuilder<'static>)>(f: F) -> Doc<'static> {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    f(&mut b);
    b.end_object().unwrap();
    b.finish().unwrap()
}

fn config_schema() -> Schema {
    let mode = Schema::enum_values(vec![
        Value::Text("auto".into()),
        Value::Text("manual".into()),
    ])
    .with_default(Value::Text("auto".into()));
    let server = Schema::object(
        vec![
            (b"host".to_vec(), Schema::text(Some(1), Some(64))),
            (
                b"port".to_vec(),
                Schema::int(Some(1), Some(65535)).with_default(Value::Int(8080)),
            ),
            (
                b"tls".to_vec(),
                Schema::boolean().with_default(Value::Bool(false)),
            ),
            (
                b"retries".to_vec(),
                Schema::array(Some(Schema::int(Some(0), Some(10))), Some(0), Some(3)),
            ),
        ],
        vec![b"host".to_vec()],
        false,
    );
    Schema::object(
        vec![
            (b"name".to_vec(), Schema::text(Some(1), Some(32))),
            (b"mode".to_vec(), mode),
            (b"ratio".to_vec(), Schema::dec(Some(0.0), Some(1.0))),
            (b"server".to_vec(), server),
            (
                b"labels".to_vec(),
                Schema::bin(Some(1), Some(8)).with_default(Value::Bytes(vec![1, 2])),
            ),
        ],
        vec![b"name".to_vec(), b"server".to_vec()],
        false,
    )
}

#[test]
fn valid_document_passes_all_descriptors() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"name").unwrap();
    b.str("edge-1").unwrap();
    b.key(b"mode").unwrap();
    b.str("manual").unwrap();
    b.key(b"ratio").unwrap();
    b.dec(0.5).unwrap();
    b.key(b"server").unwrap();
    b.begin_object().unwrap();
    b.key(b"host").unwrap();
    b.str("localhost").unwrap();
    b.key(b"port").unwrap();
    b.int(9000).unwrap();
    b.key(b"tls").unwrap();
    b.bool(true).unwrap();
    b.key(b"retries").unwrap();
    b.begin_array().unwrap();
    b.int(0).unwrap();
    b.int(3).unwrap();
    b.end_array().unwrap();
    b.end_object().unwrap();
    b.key(b"labels").unwrap();
    b.bytes(b"abc").unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    assert!(validate_schema(&doc, &config_schema(), None).is_empty());
}

#[test]
fn batch_validation_collects_all_errors_with_paths() {
    let doc = obj(|b| {
        b.key(b"name").unwrap();
        b.str("").unwrap(); // too short
        b.key(b"mode").unwrap();
        b.str("invalid").unwrap(); // not in enum
        b.key(b"ratio").unwrap();
        b.dec(2.5).unwrap(); // out of range
        b.key(b"server").unwrap();
        b.begin_object().unwrap();
        // host required missing
        b.key(b"port").unwrap();
        b.str("not-int").unwrap(); // type mismatch
        b.key(b"retries").unwrap();
        b.begin_array().unwrap();
        b.int(1).unwrap();
        b.int(99).unwrap(); // out of range item
        b.end_array().unwrap();
        b.key(b"extra").unwrap();
        b.null().unwrap(); // additional property disallowed
        b.end_object().unwrap();
        b.key(b"labels").unwrap();
        b.bytes(b"").unwrap(); // bin too short
    });
    let schema = config_schema();
    let errors = validate_schema(&doc, &schema, None);
    let got: Vec<(String, ErrorCode, Option<ValueTag>, Option<ValueTag>)> = errors
        .iter()
        .map(|d| (d.pointer(), d.code, d.expected, d.actual))
        .collect();
    let by_ptr: HashSet<(String, ErrorCode)> =
        errors.iter().map(|d| (d.pointer(), d.code)).collect();
    let expect = [
        ("/name", ErrorCode::ValueOutOfRange),
        ("/mode", ErrorCode::UnsupportedValue),
        ("/ratio", ErrorCode::ValueOutOfRange),
        ("/server/host", ErrorCode::KeyNotFound),
        ("/server/port", ErrorCode::TypeMismatch),
        ("/server/retries/1", ErrorCode::ValueOutOfRange),
        ("/server/extra", ErrorCode::UnsupportedType),
        ("/labels", ErrorCode::ValueOutOfRange),
    ];
    for (ptr, code) in expect {
        assert!(
            by_ptr.contains(&(ptr.to_string(), code)),
            "missing {ptr} {code:?} in {got:?}"
        );
    }
    assert_eq!(errors.len(), expect.len(), "unexpected errors: {got:?}");

    let port = errors
        .iter()
        .find(|d| d.pointer() == "/server/port")
        .unwrap();
    assert_eq!(port.expected, Some(ValueTag::Int));
    assert_eq!(port.actual, Some(ValueTag::Text));
    let host = errors
        .iter()
        .find(|d| d.pointer() == "/server/host")
        .unwrap();
    assert_eq!(host.expected, Some(ValueTag::Text));
    assert_eq!(host.actual, None);
}

#[cfg(feature = "json")]
#[test]
fn validation_attaches_source_map_positions() {
    let src = "{\n  \"name\": \"ok\",\n  \"mode\": \"nope\",\n  \"server\": {\n    \"host\": 12,\n    \"port\": 1,\n    \"retries\": [1]\n  }\n}\n";
    let (doc, map) = Doc::from_json_with_source(src).unwrap();
    let schema = config_schema();
    let errors = validate_schema(&doc, &schema, Some(&map));
    assert_eq!(errors.len(), 2, "{errors:?}");
    let mode = errors.iter().find(|d| d.pointer() == "/mode").unwrap();
    assert_eq!(mode.code, ErrorCode::UnsupportedValue);
    assert_eq!(
        mode.start,
        Some(LineCol {
            line: 3,
            column: 11
        })
    );
    assert_eq!(mode.byte_start, Some(src.find("\"nope\"").unwrap() as u32));

    let host = errors
        .iter()
        .find(|d| d.pointer() == "/server/host")
        .unwrap();
    assert_eq!(host.code, ErrorCode::TypeMismatch);
    assert_eq!(host.expected, Some(ValueTag::Text));
    assert_eq!(host.actual, Some(ValueTag::Int));
    assert_eq!(
        host.start,
        Some(LineCol {
            line: 5,
            column: 13
        })
    );
}

#[test]
fn defaults_are_applied_recursively() {
    let doc = obj(|b| {
        b.key(b"name").unwrap();
        b.str("x").unwrap();
        b.key(b"mode").unwrap();
        b.str("manual").unwrap();
        b.key(b"ratio").unwrap();
        b.dec(0.25).unwrap();
        b.key(b"server").unwrap();
        b.begin_object().unwrap();
        b.key(b"host").unwrap();
        b.str("h").unwrap();
        b.end_object().unwrap();
    });
    let schema = config_schema();
    let filled = schema.apply_defaults(&doc).unwrap();
    assert_eq!(filled.get_path("mode").unwrap().as_str().unwrap(), "manual");
    assert_eq!(filled.get_path("server.port").unwrap().as_i64(), Some(8080));
    assert_eq!(
        filled.get_path("server.tls").unwrap().as_bool(),
        Some(false)
    );
    assert_eq!(
        filled.get_path("labels").unwrap().as_bytes().unwrap(),
        &[1, 2]
    );
    // Defaults produce a document that validates cleanly once required host
    // is present (labels default inserted, mode kept).
    assert!(validate_schema(&filled, &schema, None).is_empty());
    assert_eq!(
        Schema::int(Some(1), Some(2))
            .with_default(Value::Int(1))
            .default_value(),
        Some(&Value::Int(1))
    );
}

#[test]
fn json_schema_mapping_and_extension_point() {
    let schema = config_schema();
    let js = JsonSchemaMapping::to_json_schema(&schema);
    assert_eq!(js, schema.to_json_schema());
    assert!(js.contains("\"type\":\"object\""));
    assert!(js.contains("\"required\":[\"name\",\"server\"]"));
    assert!(js.contains("\"additionalProperties\":false"));
    assert!(js.contains("\"minimum\":1"));
    assert!(js.contains("\"maxItems\":3"));
    assert!(js.contains("\"enum\":[\"auto\",\"manual\"]"));

    // Extension point: a custom mapper can wrap/replace the default output.
    struct Pretty;
    impl JsonSchemaMapping for Pretty {
        fn to_json_schema(&self) -> String {
            String::from("custom")
        }
    }
    assert_eq!(Pretty.to_json_schema(), "custom");
}

#[test]
fn descriptors_cover_kinds_and_edge_cases() {
    let int_schema = Schema::int(None, None);
    assert_eq!(int_schema.expected_tag(), Some(ValueTag::Int));
    assert_eq!(Schema::any().expected_tag(), None);
    assert!(matches!(int_schema.kind, SchemaKind::Int { .. }));

    // Null/Bool/Dec/Text/Bin checks and missing property without schema.
    let schema = Schema::object(
        vec![
            (b"n".to_vec(), Schema::null()),
            (b"b".to_vec(), Schema::boolean()),
            (b"d".to_vec(), Schema::dec(None, None)),
            (b"t".to_vec(), Schema::text(None, None)),
            (b"x".to_vec(), Schema::bin(None, None)),
            (
                b"e".to_vec(),
                Schema::enum_values(vec![Value::Int(1), Value::Int(2)]),
            ),
        ],
        vec![],
        true,
    );
    let doc = obj(|b| {
        b.key(b"n").unwrap();
        b.null().unwrap();
        b.key(b"b").unwrap();
        b.bool(true).unwrap();
        b.key(b"d").unwrap();
        b.dec(f64::NAN).unwrap();
        b.key(b"t").unwrap();
        b.text_bytes(&[0xff]).unwrap(); // invalid UTF-8
        b.key(b"x").unwrap();
        b.bytes(b"").unwrap();
        b.key(b"e").unwrap();
        b.int(2).unwrap();
        b.key(b"free").unwrap();
        b.int(1).unwrap();
    });
    let errors = validate_schema(&doc, &schema, None);
    let codes: Vec<_> = errors.iter().map(|e| (e.pointer(), e.code)).collect();
    assert_eq!(
        codes,
        vec![
            ("/d".to_string(), ErrorCode::ValueOutOfRange),
            ("/t".to_string(), ErrorCode::InvalidUtf8)
        ]
    );

    // Array min/max item counts and root type mismatch.
    let arr_schema = Schema::array(Some(Schema::int(None, None)), Some(2), Some(3));
    let mut b = DocBuilder::new();
    b.begin_array().unwrap();
    b.int(1).unwrap();
    b.end_array().unwrap();
    let d = b.finish().unwrap();
    let e = validate_schema(&d, &arr_schema, None);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].code, ErrorCode::ValueOutOfRange);
    assert_eq!(e[0].expected, Some(ValueTag::Array));

    let mut b = DocBuilder::new();
    b.str("no").unwrap();
    let d = b.finish().unwrap();
    let e = validate_schema(&d, &arr_schema, None);
    assert_eq!(e[0].code, ErrorCode::TypeMismatch);
}

#[test]
fn validation_fuzz_never_panics() {
    let schema = config_schema();
    let mut state = 0xdead_beef_cafe_babeu64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    fn build(next: &mut impl FnMut() -> u64, b: &mut DocBuilder<'static>, depth: u32) {
        match next() % if depth > 1 { 5 } else { 8 } {
            0 => b.null().unwrap(),
            1 => b.bool(next() % 2 == 0).unwrap(),
            2 => b.int(next() as i64).unwrap(),
            3 => b.dec((next() % 1000) as f64 / 100.0).unwrap(),
            4 => b.str("x").unwrap(),
            5 => {
                b.begin_array().unwrap();
                for _ in 0..(next() % 4) {
                    build(next, b, depth + 1);
                }
                b.end_array().unwrap();
            }
            6 => {
                b.begin_object().unwrap();
                for i in 0..(next() % 4) {
                    let k: &[u8] = match i {
                        0 => b"host",
                        1 => b"port",
                        2 => b"mode",
                        _ => b"extra",
                    };
                    b.key(k).unwrap();
                    build(next, b, depth + 1);
                }
                b.end_object().unwrap();
            }
            _ => b.bytes(&[1, 2, 3]).unwrap(),
        }
    }
    for _ in 0..200 {
        let mut b = DocBuilder::new();
        build(&mut next, &mut b, 0);
        let d = b.finish().unwrap();
        let errs = validate_schema(&d, &schema, None);
        for e in &errs {
            assert!(e.path.len() <= 128);
            let _ = e.to_string();
        }
        let _ = schema.apply_defaults(&d).unwrap();
    }
}

#[test]
fn apply_defaults_recurses_into_inserted_objects() {
    let nested = Schema::object(
        vec![(
            b"b".to_vec(),
            Schema::int(None, None).with_default(Value::Int(5)),
        )],
        vec![],
        true,
    )
    .with_default(Value::Object(vec![]));
    let schema = Schema::object(
        vec![
            (b"a".to_vec(), nested.clone()),
            (b"keep".to_vec(), Schema::int(None, None)),
        ],
        vec![],
        true,
    );
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.end_object().unwrap();
    let empty = b.finish().unwrap();
    let filled = schema.apply_defaults(&empty).unwrap();
    assert_eq!(filled.get_path("a.b").unwrap().as_i64(), Some(5));
    // Existing object with the same schema also receives the nested default.
    let existing = obj(|b| {
        b.key(b"a").unwrap();
        b.begin_object().unwrap();
        b.end_object().unwrap();
    });
    let filled_existing = schema.apply_defaults(&existing).unwrap();
    assert_eq!(filled_existing.get_path("a.b").unwrap().as_i64(), Some(5));
    // Existing values are preserved.
    let custom = obj(|b| {
        b.key(b"a").unwrap();
        b.begin_object().unwrap();
        b.key(b"b").unwrap();
        b.int(9).unwrap();
        b.end_object().unwrap();
        b.key(b"keep").unwrap();
        b.int(1).unwrap();
    });
    let filled_custom = schema.apply_defaults(&custom).unwrap();
    assert_eq!(filled_custom.get_path("a.b").unwrap().as_i64(), Some(9));
    assert_eq!(filled_custom.get_path("keep").unwrap().as_i64(), Some(1));
}

#[test]
fn json_schema_output_is_valid_json_for_special_values_and_raw_keys() {
    let schema = Schema {
        kind: SchemaKind::Object {
            properties: vec![
                (vec![0xff], Schema::dec(Some(f64::NAN), Some(f64::INFINITY))),
                (
                    b"~key".to_vec(),
                    Schema::enum_values(vec![
                        Value::Dec(f64::NAN),
                        Value::Dec(f64::NEG_INFINITY),
                        Value::Dec(f64::INFINITY),
                        Value::Text("~x".into()),
                        Value::Bytes(vec![0xff]),
                        Value::TextBytes(vec![0xfe]),
                    ]),
                ),
            ],
            required: vec![vec![0xff]],
            allow_additional: false,
        },
        default: None,
    };
    let text = schema.to_json_schema();
    assert!(!text.contains('\u{FFFD}'), "lossy output: {text}");
    assert_eq!(text, schema.to_json_schema());
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let props = parsed.get("properties").unwrap().as_object().unwrap();
    // ~ is escaped injectively for keys; raw 0xff is ~ff; non-UTF8 is not lossy.
    // All byte-path outputs escape literal `~` as `~0`, so `~ff` is
    // unambiguous and distinct from raw byte 0xff encoded as `~ff`.
    let raw_prop = props.get("~ff").expect("raw key 0xff -> ~ff");
    assert_eq!(raw_prop["minimum"], serde_json::json!("NaN"));
    assert_eq!(raw_prop["maximum"], serde_json::json!("inf"));
    let enum_prop = props.get("~0key").expect("key ~key -> ~0key");
    let values = enum_prop["enum"].as_array().unwrap();
    assert_eq!(
        values,
        &vec![
            serde_json::json!("NaN"),
            serde_json::json!("-inf"),
            serde_json::json!("inf"),
            serde_json::json!("~0x"),
            serde_json::json!("~ff"),
            serde_json::json!("~fe"),
        ]
    );
    assert!(values.iter().all(|v| !v.is_null()));
    assert_eq!(
        parsed["required"],
        serde_json::json!(["~ff"]),
        "required keys use the same injective encoding"
    );

    // Collision regressions: literal "~80" text vs raw byte 0x80, and
    // literal key "~ff" vs raw key [0xff].
    let collision = Schema::object(
        vec![
            (b"~ff".to_vec(), Schema::null()),
            (vec![0xff], Schema::null()),
        ],
        vec![],
        true,
    );
    let parsed_collision: serde_json::Value =
        serde_json::from_str(&collision.to_json_schema()).unwrap();
    let cprops = parsed_collision["properties"].as_object().unwrap();
    assert!(cprops.contains_key("~0ff"));
    assert!(cprops.contains_key("~ff"));
    assert_eq!(cprops.len(), 2);
    let byte_collision = Schema::enum_values(vec![
        Value::Text("~80".into()),
        Value::Bytes(b"~80".to_vec()),
        Value::Bytes(vec![0x80]),
        Value::Text("~ff".into()),
        Value::TextBytes(vec![0xff]),
    ]);
    let parsed_bytes: serde_json::Value =
        serde_json::from_str(&byte_collision.to_json_schema()).unwrap();
    let vals = parsed_bytes["enum"].as_array().unwrap();
    assert_eq!(vals.len(), 5);
    assert_eq!(vals[0], serde_json::json!("~080"));
    assert_eq!(vals[1], serde_json::json!("~080"));
    assert_eq!(vals[2], serde_json::json!("~80"));
    assert_ne!(vals[0], vals[2]);
    assert_eq!(vals[3], serde_json::json!("~0ff"));
    assert_eq!(vals[4], serde_json::json!("~ff"));
    assert_ne!(vals[3], vals[4]);

    // Valid UTF-8 byte strings share the same injective `~0` encoding.
    let valid_bytes = Schema::enum_values(vec![
        Value::TextBytes(b"a~b".to_vec()),
        Value::Bytes(b"~raw".to_vec()),
    ]);
    let parsed_valid: serde_json::Value =
        serde_json::from_str(&valid_bytes.to_json_schema()).unwrap();
    assert_eq!(parsed_valid["enum"], serde_json::json!(["a~0b", "~0raw"]));

    // Ordinary text and schema structure remain standard JSON Schema.
    let simple = config_schema();
    let parsed_simple: serde_json::Value = serde_json::from_str(&simple.to_json_schema()).unwrap();
    assert_eq!(parsed_simple["type"], "object");
}
