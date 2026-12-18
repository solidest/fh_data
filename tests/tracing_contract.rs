//! Tracing baseline contract tests: span names/fields, trace context
//! inheritance, error events and no-subscriber compatibility.

use fh_data::*;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

#[derive(Clone, Debug, PartialEq)]
enum FieldValue {
    Str(String),
    U64(u64),
    I64(i64),
    F64(f64),
    Bool(bool),
    Debug(String),
}

impl FieldValue {
    fn as_str(&self) -> Option<&str> {
        match self {
            FieldValue::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_u64(&self) -> Option<u64> {
        match self {
            FieldValue::U64(v) => Some(*v),
            FieldValue::I64(v) if *v >= 0 => Some(*v as u64),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct SpanRecord {
    id: u64,
    name: String,
    level: String,
    fields: HashMap<String, FieldValue>,
    parent: Option<u64>,
}

#[derive(Clone, Debug)]
struct EventRecord {
    level: String,
    target: String,
    fields: HashMap<String, FieldValue>,
    span_id: Option<u64>,
}

#[derive(Default)]
struct CaptureState {
    next_id: u64,
    spans: HashMap<u64, SpanRecord>,
    events: Vec<EventRecord>,
    stack: Vec<u64>,
}

#[derive(Clone, Default)]
struct Capture {
    state: Arc<Mutex<CaptureState>>,
}

#[derive(Default)]
struct FieldVisitor {
    fields: HashMap<String, FieldValue>,
}

impl Visit for FieldVisitor {
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.fields
            .insert(field.name().to_string(), FieldValue::F64(value));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields
            .insert(field.name().to_string(), FieldValue::I64(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields
            .insert(field.name().to_string(), FieldValue::U64(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields
            .insert(field.name().to_string(), FieldValue::Bool(value));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields
            .insert(field.name().to_string(), FieldValue::Str(value.to_string()));
    }
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.fields.insert(
            field.name().to_string(),
            FieldValue::Debug(format!("{value:?}")),
        );
    }
}

impl Capture {
    fn new() -> Self {
        Capture::default()
    }

    fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        tracing::subscriber::with_default(self.clone(), f)
    }

    fn spans(&self) -> Vec<SpanRecord> {
        let mut v: Vec<_> = self.state.lock().unwrap().spans.values().cloned().collect();
        v.sort_by_key(|s| s.id);
        v
    }

    fn events(&self) -> Vec<EventRecord> {
        self.state.lock().unwrap().events.clone()
    }

    fn span_named(&self, name: &str) -> SpanRecord {
        self.spans()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("missing span {name:?}"))
    }

    fn span_by_id(&self, id: u64) -> Option<SpanRecord> {
        self.state.lock().unwrap().spans.get(&id).cloned()
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut visitor = FieldVisitor::default();
        span.record(&mut visitor);
        let mut st = self.state.lock().unwrap();
        st.next_id += 1;
        let id = st.next_id;
        let parent = span
            .parent()
            .map(|p| p.into_u64())
            .or_else(|| st.stack.last().copied());
        st.spans.insert(
            id,
            SpanRecord {
                id,
                name: span.metadata().name().to_string(),
                level: span.metadata().level().to_string(),
                fields: visitor.fields,
                parent,
            },
        );
        Id::from_u64(id)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut visitor = FieldVisitor::default();
        values.record(&mut visitor);
        let mut st = self.state.lock().unwrap();
        if let Some(rec) = st.spans.get_mut(&span.into_u64()) {
            for (k, v) in visitor.fields {
                rec.fields.insert(k, v);
            }
        }
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let mut st = self.state.lock().unwrap();
        let span_id = st.stack.last().copied();
        st.events.push(EventRecord {
            level: event.metadata().level().to_string(),
            target: event.metadata().target().to_string(),
            fields: visitor.fields,
            span_id,
        });
    }

    fn enter(&self, span: &Id) {
        self.state.lock().unwrap().stack.push(span.into_u64());
    }

    fn exit(&self, span: &Id) {
        let mut st = self.state.lock().unwrap();
        if st.stack.last().copied() == Some(span.into_u64()) {
            st.stack.pop();
        } else if let Some(pos) = st.stack.iter().rposition(|id| *id == span.into_u64()) {
            st.stack.remove(pos);
        }
    }
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn assert_valid_root_span(span: &SpanRecord) {
    assert_eq!(span.level, "TRACE", "span {} must be TRACE", span.name);
    assert!(
        span.parent.is_none(),
        "root span {} has tracing parent",
        span.name
    );
    let trace_id = span
        .fields
        .get("fh.trace_id")
        .and_then(FieldValue::as_str)
        .unwrap_or_else(|| panic!("span {} missing fh.trace_id", span.name));
    let span_id = span
        .fields
        .get("fh.span_id")
        .and_then(FieldValue::as_str)
        .unwrap_or_else(|| panic!("span {} missing fh.span_id", span.name));
    assert!(is_hex(trace_id, 32), "bad trace_id {trace_id:?}");
    assert!(is_hex(span_id, 16), "bad span_id {span_id:?}");
    assert_ne!(trace_id, "0".repeat(32));
    assert_ne!(span_id, "0".repeat(16));
    let flags = span
        .fields
        .get("fh.trace_flags")
        .and_then(FieldValue::as_u64)
        .unwrap_or_else(|| panic!("span {} missing fh.trace_flags", span.name));
    assert_eq!(flags, 1);
    // Root span has no parent_span_id value.
    assert!(
        !span.fields.contains_key("fh.parent_span_id"),
        "root span {} unexpectedly has parent: {:?}",
        span.name,
        span.fields
    );
}

#[test]
fn tracing_span_names_levels_and_root_fields() {
    let capture = Capture::new();
    capture.run(|| {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(b"a").unwrap();
        b.int(1).unwrap();
        b.end_object().unwrap();
        let doc = b.finish().unwrap();

        let bytes = doc.encode_fhbin().unwrap();
        let _ = decode(&bytes).unwrap();
        let mut out = Vec::new();
        doc.encode_fhbin_into(&mut out).unwrap();

        #[cfg(feature = "json")]
        {
            let json = Doc::from_json(r#"{"a":1}"#).unwrap();
            let js = json.to_json_string().unwrap();
            assert_eq!(js, r#"{"a":1}"#);
            let mut jv = Vec::new();
            json.write_json(&mut jv).unwrap();
            let _ = Doc::from_json_owned(String::from(r#"{"a":1}"#)).unwrap();
        }

        #[cfg(feature = "toml")]
        {
            let toml = Doc::from_toml("a = 1\n").unwrap();
            assert_eq!(toml.to_toml_string().unwrap(), "a = 1\n");
        }

        #[cfg(feature = "msgpack")]
        {
            let mp = Doc::from_msgpack(&[0x81, 0xa1, b'a', 0x07]).unwrap();
            let mp_bytes = mp.to_msgpack_vec().unwrap();
            let _ = Doc::from_msgpack_owned(mp_bytes).unwrap();
            let mut mv = Vec::new();
            mp.write_msgpack(&mut mv).unwrap();
        }
    });

    #[allow(unused_mut)]
    let mut expected = vec!["fh_data.decode", "fh_data.encode"];
    #[cfg(feature = "json")]
    expected.extend(["fh_data.from_json", "fh_data.to_json"]);
    #[cfg(feature = "toml")]
    expected.extend(["fh_data.from_toml", "fh_data.to_toml"]);
    #[cfg(feature = "msgpack")]
    expected.extend(["fh_data.from_msgpack", "fh_data.to_msgpack"]);
    let spans = capture.spans();
    for name in expected {
        let span = capture.span_named(name);
        assert_valid_root_span(&span);
        assert!(spans.iter().any(|s| s.name == name));
    }
    assert!(spans.iter().all(|s| s.level == "TRACE"));
}

#[test]
fn tracing_trace_context_inheritance_and_override() {
    let wire = {
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(b"a").unwrap();
        b.int(1).unwrap();
        b.end_object().unwrap();
        b.finish().unwrap().encode_fhbin().unwrap()
    };
    let parent = TraceContext::new(
        0x0123456789abcdef_fedcba9876543210,
        0x1122334455667788,
        0b101,
    );
    let capture = Capture::new();
    capture.run(|| {
        with_trace_context(parent, || {
            let doc = decode(&wire).unwrap();
            assert_eq!(doc.root().get_key(b"a").unwrap().as_i64(), Some(1));
        });
    });
    let span = capture.span_named("fh_data.decode");
    assert_eq!(
        span.fields.get("fh.trace_id").and_then(FieldValue::as_str),
        Some("0123456789abcdeffedcba9876543210")
    );
    let child_span_id = span
        .fields
        .get("fh.span_id")
        .and_then(FieldValue::as_str)
        .expect("missing child span_id");
    assert!(is_hex(child_span_id, 16));
    assert_ne!(child_span_id, "1122334455667788");
    assert_eq!(
        span.fields
            .get("fh.parent_span_id")
            .and_then(FieldValue::as_str),
        Some("1122334455667788")
    );
    assert_eq!(
        span.fields
            .get("fh.trace_flags")
            .and_then(FieldValue::as_u64),
        Some(0b101)
    );

    let inner = TraceContext::new(
        0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111,
        0x0102030405060708,
        0,
    );
    let capture2 = Capture::new();
    capture2.run(|| {
        with_trace_context(parent, || {
            with_trace_context(inner, || {
                let _ = decode(&wire).unwrap();
            });
            let _ = decode(&wire).unwrap();
        });
    });
    let spans = capture2.spans();
    let decode_spans: Vec<_> = spans
        .iter()
        .filter(|s| s.name == "fh_data.decode")
        .collect();
    assert_eq!(decode_spans.len(), 2);
    let inner_span = decode_spans[0];
    assert_eq!(
        inner_span
            .fields
            .get("fh.trace_id")
            .and_then(FieldValue::as_str),
        Some("aaaabbbbccccddddeeeeffff00001111")
    );
    assert_eq!(
        inner_span
            .fields
            .get("fh.parent_span_id")
            .and_then(FieldValue::as_str),
        Some("0102030405060708")
    );
    assert_eq!(
        inner_span
            .fields
            .get("fh.trace_flags")
            .and_then(FieldValue::as_u64),
        Some(0)
    );
    let restored = decode_spans[1];
    assert_eq!(
        restored
            .fields
            .get("fh.trace_id")
            .and_then(FieldValue::as_str),
        Some("0123456789abcdeffedcba9876543210")
    );
    assert_eq!(
        restored
            .fields
            .get("fh.parent_span_id")
            .and_then(FieldValue::as_str),
        Some("1122334455667788")
    );
}

#[test]
fn tracing_error_events_carry_code_position_and_operation() {
    let capture = Capture::new();
    capture.run(|| {
        // Malformed FhBin header (at least HEADER_BASE bytes so magic is checked).
        let _ = decode(b"BAD!000000").unwrap_err();
        // Limit exceeded.
        let mut b = DocBuilder::new();
        b.begin_array().unwrap();
        for i in 0..3 {
            b.int(i).unwrap();
        }
        b.end_array().unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.encode_fhbin().unwrap();
        let _ = decode_with_limits(
            &wire,
            DecodeLimits {
                max_nodes: 2,
                max_keys: usize::MAX,
                max_alloc_bytes: usize::MAX,
            },
        )
        .unwrap_err();

        #[cfg(feature = "json")]
        {
            let _ = Doc::from_json("{\"a\":1,}").unwrap_err();
            let _ = Doc::from_json(r#"{"a":1,"a":2}"#).unwrap_err();
            let mut bb = DocBuilder::new();
            bb.bytes(b"x").unwrap();
            let _ = bb.finish().unwrap().to_json_string().unwrap_err();
        }
        #[cfg(feature = "toml")]
        {
            let _ = Doc::from_toml("a = \n").unwrap_err();
            let mut tb = DocBuilder::new();
            tb.int(1).unwrap();
            let _ = tb.finish().unwrap().to_toml_string().unwrap_err();
        }
        #[cfg(feature = "msgpack")]
        {
            let _ = Doc::from_msgpack(&[0x81, 0x01, 0x02]).unwrap_err();
            let _ = Doc::from_msgpack(&[0xcf, 0x80, 0, 0, 0, 0, 0, 0, 0]).unwrap_err();
            let _ = Doc::from_msgpack(&[0xd4, 0x01, 0x00]).unwrap_err();
            let _ = Doc::from_msgpack(&[0xa1, 0xff]).unwrap_err();
        }
    });

    let events = capture.events();
    let has_event = |format: &str, operation: &str, code: &str| {
        events.iter().any(|e| {
            e.target == "fh_data"
                && matches!(e.level.as_str(), "WARN" | "ERROR")
                && e.fields.get("format").and_then(FieldValue::as_str) == Some(format)
                && e.fields.get("operation").and_then(FieldValue::as_str) == Some(operation)
                && e.fields.get("code").and_then(FieldValue::as_str) == Some(code)
        })
    };
    assert!(has_event("fhbin", "decode", "InvalidHeader"));
    assert!(has_event("fhbin", "decode", "LimitExceeded"));
    #[cfg(feature = "json")]
    {
        assert!(has_event("json", "from_json", "InvalidSyntax"));
        assert!(has_event("json", "from_json", "DuplicateKey"));
        assert!(has_event("json", "to_json", "UnsupportedValue"));
    }
    #[cfg(feature = "toml")]
    {
        assert!(has_event("toml", "from_toml", "InvalidSyntax"));
        assert!(has_event("toml", "to_toml", "UnsupportedType"));
    }
    #[cfg(feature = "msgpack")]
    {
        assert!(has_event("msgpack", "from_msgpack", "InvalidKeyType"));
        assert!(has_event("msgpack", "from_msgpack", "ValueOutOfRange"));
        assert!(has_event("msgpack", "from_msgpack", "UnsupportedType"));
        assert!(has_event("msgpack", "from_msgpack", "InvalidUtf8"));
    }

    for e in &events {
        if e.target != "fh_data" {
            continue;
        }
        assert!(
            matches!(e.level.as_str(), "WARN" | "ERROR"),
            "level={}",
            e.level
        );
        assert!(e.fields.contains_key("code"));
        assert!(e.fields.contains_key("operation"));
        assert!(e.fields.contains_key("format"));
        let span_id = e.span_id.expect("error event not inside span");
        let span = capture.span_by_id(span_id).expect("event span missing");
        assert!(span.name.starts_with("fh_data."));
        if span.name == "fh_data.decode"
            && e.fields.get("code").and_then(FieldValue::as_str) == Some("InvalidHeader")
        {
            assert!(e.fields.get("bytes").and_then(FieldValue::as_u64).is_some());
            assert!(e.fields.get("pos").and_then(FieldValue::as_u64).is_some());
        }
    }
}

#[test]
fn tracing_no_subscriber_operations_succeed_without_initialization() {
    let mut b = DocBuilder::new();
    b.begin_object().unwrap();
    b.key(b"a").unwrap();
    b.int(1).unwrap();
    b.end_object().unwrap();
    let doc = b.finish().unwrap();
    let wire = doc.encode_fhbin().unwrap();
    let decoded = decode(&wire).unwrap();
    assert!(decoded == doc);
    #[cfg(feature = "json")]
    {
        let jdoc = Doc::from_json(r#"{"a":1}"#).unwrap();
        assert_eq!(jdoc.to_json_string().unwrap(), r#"{"a":1}"#);
        assert!(Doc::from_json("{").is_err());
    }
    #[cfg(feature = "toml")]
    {
        let tdoc = Doc::from_toml("a = 1\n").unwrap();
        assert_eq!(tdoc.to_toml_string().unwrap(), "a = 1\n");
    }
    #[cfg(feature = "msgpack")]
    {
        let mp = doc.to_msgpack_vec().unwrap();
        assert!(Doc::from_msgpack(&mp).unwrap() == doc);
    }
}

#[cfg(not(miri))]
#[test]
fn tracing_fmt_subscriber_interoperability() {
    use std::io;
    use std::sync::Mutex as StdMutex;
    use tracing_subscriber::fmt;

    struct BufferWriter(Arc<StdMutex<Vec<u8>>>);
    impl io::Write for BufferWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl<'a> fmt::MakeWriter<'a> for BufferWriter {
        type Writer = BufferWriter;
        fn make_writer(&'a self) -> Self::Writer {
            BufferWriter(Arc::clone(&self.0))
        }
    }

    let buf = Arc::new(StdMutex::new(Vec::new()));
    let subscriber = fmt::Subscriber::builder()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_span_events(fmt::format::FmtSpan::NEW | fmt::format::FmtSpan::CLOSE)
        .with_writer(BufferWriter(Arc::clone(&buf)))
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let _ = decode(b"BAD!000000").unwrap_err();
        let mut b = DocBuilder::new();
        b.begin_object().unwrap();
        b.key(b"a").unwrap();
        b.int(1).unwrap();
        b.end_object().unwrap();
        let doc = b.finish().unwrap();
        let wire = doc.encode_fhbin().unwrap();
        let _ = decode(&wire).unwrap();
    });
    let out = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
    assert!(
        out.contains("fh_data.decode"),
        "fmt subscriber output missing span: {out}"
    );
    assert!(
        out.contains("fh_data.encode"),
        "fmt subscriber output missing span: {out}"
    );
    assert!(
        out.contains("fh_data.error"),
        "fmt subscriber output missing error event: {out}"
    );
    assert!(
        out.contains("fh.trace_id"),
        "fmt subscriber output missing trace field: {out}"
    );
}
