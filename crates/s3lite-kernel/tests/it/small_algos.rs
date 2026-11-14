//! trie, words (edit distance), randreader, workers, url escaping, mimedb, xtime.
use s3lite_kernel::domain::kernel::{mimedb, randreader, trie, url, words, workers, xtime};
use std::io::Read;

#[test]
fn trie_insert_counts_unique_keys_and_matches_prefixes_in_order() {
    let mut t = trie::NewTrie();
    assert_eq!(t.Size(), 0);
    assert!(t.PrefixMatch("a").is_empty());
    for k in ["apple", "app", "apricot", "banana", "app", ""] {
        t.Insert(k);
    }
    // duplicate "app" does not count twice; the empty key is a real key
    assert_eq!(t.Size(), 5);
    assert_eq!(t.PrefixMatch("app"), vec!["app", "apple"]);
    assert_eq!(t.PrefixMatch("ap"), vec!["app", "apple", "apricot"]);
    assert_eq!(t.PrefixMatch("b"), vec!["banana"]);
    assert_eq!(t.PrefixMatch("c"), Vec::<String>::new());
    assert_eq!(t.PrefixMatch("banana!"), Vec::<String>::new());
    // empty prefix walks everything, the empty key first
    assert_eq!(t.PrefixMatch(""), vec!["", "app", "apple", "apricot", "banana"]);
    assert!(t.findNode("zzz").is_none());
}

#[test]
fn trie_handles_multibyte_keys_by_char() {
    let mut t = trie::NewTrie();
    t.Insert("héllo");
    t.Insert("hé");
    assert_eq!(t.PrefixMatch("hé"), vec!["hé", "héllo"]);
    assert_eq!(t.Walk(t.Root()).len(), 2);
    let d = trie::Node::newNode();
    assert!(t.Walk(&d).is_empty());
}

#[test]
fn damerau_levenshtein_distances() {
    use words::DamerauLevenshteinDistance as d;
    assert_eq!(d("", ""), 0);
    assert_eq!(d("abc", ""), 3);
    assert_eq!(d("", "abcd"), 4);
    assert_eq!(d("kitten", "sitting"), 3);
    assert_eq!(d("same", "same"), 0);
    // a transposition costs one edit
    assert_eq!(d("ab", "ba"), 1);
    assert_eq!(d("ca", "abc"), 2); // unrestricted variant: ca -> ac -> abc
    assert_eq!(d("héllo", "hello"), 1);
    // symmetric
    assert_eq!(d("listt", "sitl"), d("sitl", "listt"));
}

#[test]
fn randreader_fills_any_length_and_is_not_constant() {
    let mut r = randreader::New();
    for n in [0usize, 1, 7, 8, 9, 100, 4096] {
        let mut buf = vec![0u8; n];
        assert_eq!(r.read(&mut buf).unwrap(), n);
    }
    let mut a = vec![0u8; 64];
    let mut b = vec![0u8; 64];
    r.read_exact(&mut a).unwrap();
    r.read_exact(&mut b).unwrap();
    assert_ne!(a, b);
    assert!(a.iter().any(|x| *x != 0));
    // a clone continues with the same stream
    let mut c = r.clone();
    let mut x = vec![0u8; 33];
    let mut y = vec![0u8; 33];
    r.read_exact(&mut x).unwrap();
    c.read_exact(&mut y).unwrap();
    assert_eq!(x, y);
}

#[tokio::test]
async fn randreader_async_read_fills_the_buffer() {
    let mut r = randreader::New();
    let mut buf = vec![0u8; 1000];
    tokio::io::AsyncReadExt::read_exact(&mut r, &mut buf).await.unwrap();
    assert!(buf.iter().any(|x| *x != 0));
    let mut empty: [u8; 0] = [];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut r, &mut empty).await.unwrap(), 0);
}

#[test]
fn workers_new_validates_the_ticket_count() {
    assert_eq!(workers::New(0u64).unwrap_err().to_string(), "n must be > 0");
    // an unsigned value that does not fit i64
    assert_eq!(workers::New(u64::MAX).unwrap_err().to_string(), "n must be > 0");
    let w = workers::New(3u64).unwrap();
    assert_eq!(w.Size(), 3);
    assert_eq!(format!("{w:?}"), "Workers{size: 3}");
}

#[tokio::test]
async fn workers_take_give_wait_and_try_take() {
    let w = std::sync::Arc::new(workers::New(2u64).unwrap());
    w.Take().await;
    assert!(w.TryTake());
    assert!(!w.TryTake(), "both tickets are out");
    // Take blocks until a ticket comes back
    let blocked = {
        let w = w.clone();
        tokio::spawn(async move { w.Take().await })
    };
    tokio::task::yield_now().await;
    assert!(!blocked.is_finished());
    w.Give();
    blocked.await.unwrap();
    // Wait returns only once every ticket is back
    let waiter = {
        let w = w.clone();
        tokio::spawn(async move { w.Wait().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(!waiter.is_finished());
    w.Give();
    w.Give();
    waiter.await.unwrap();
}

#[test]
fn workers_give_without_take_panics() {
    let w = workers::New(1u64).unwrap();
    let msg = s3lite_testkit::catch_panic(|| w.Give()).unwrap_err();
    assert_eq!(msg, "Wait and Give mismatch");
}

#[test]
fn url_unescape_decodes_percent_sequences_and_plus_only_for_queries() {
    assert_eq!(url::QueryUnescape("a%20b+c%2F").unwrap(), "a b c/");
    assert_eq!(url::PathUnescape("a%20b+c%2f").unwrap(), "a b+c/");
    assert_eq!(url::PathUnescape("").unwrap(), "");
    assert_eq!(url::PathUnescape("plain").unwrap(), "plain");
    // invalid UTF-8 produced by the escapes is replaced, not rejected
    assert_eq!(url::PathUnescape("%ff").unwrap(), "\u{fffd}");
}

#[test]
fn url_unescape_reports_the_bad_escape() {
    assert_eq!(url::PathUnescape("100%").unwrap_err().to_string(), "invalid URL escape \"%\"");
    assert_eq!(url::PathUnescape("%4").unwrap_err().to_string(), "invalid URL escape \"%4\"");
    assert_eq!(url::PathUnescape("%zz").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(url::QueryUnescape("ab%g1cd").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
    assert_eq!(url::QueryUnescape("%1g").unwrap_err().to_string(), "invalid URL escape \"%1g\"");
}

#[test]
fn url_escape_keeps_unreserved_and_encodes_the_rest() {
    assert_eq!(url::QueryEscape("a b/c?d=e&f~g-h_i.j"), "a+b%2Fc%3Fd%3De%26f~g-h_i.j");
    assert_eq!(url::PathEscape("a b/c?d=e&f$+:@"), "a%20b%2Fc%3Fd=e&f$+:@");
    assert_eq!(url::QueryEscape("é"), "%C3%A9");
    assert_eq!(url::PathEscape("é"), "%C3%A9");
    for s in ["", "abc", "a b+c/é%", "~-_."] {
        assert_eq!(url::QueryUnescape(&url::QueryEscape(s)).unwrap(), s);
        assert_eq!(url::PathUnescape(&url::PathEscape(s)).unwrap(), s);
    }
}

#[test]
fn mimedb_resolves_extensions() {
    assert_eq!(mimedb::TypeByExtension(".html"), "text/html");
    assert_eq!(mimedb::TypeByExtension("HTML"), "text/html");
    assert_eq!(mimedb::TypeByExtension(".PNG"), "image/png");
    assert_eq!(mimedb::TypeByExtension("..png"), "application/octet-stream", "only one leading dot is removed");
    assert_eq!(mimedb::TypeByExtension(""), "application/octet-stream");
    assert_eq!(mimedb::TypeByExtension(".definitely-unknown"), "application/octet-stream");
}

#[test]
fn mimedb_db_entry_returns_exact_keys_with_compressible_flag() {
    let (ct, compressible) = mimedb::DBEntry("html").unwrap();
    assert_eq!(ct, "text/html");
    assert!(!compressible);
    let (ct, compressible) = mimedb::DBEntry("png").unwrap();
    assert_eq!(ct, "image/png");
    assert!(!compressible);
    assert!(mimedb::DBEntry(".html").is_none());
    assert!(mimedb::DBEntry("HTML").is_none());
    assert!(mimedb::DBEntry("nope").is_none());
}

#[test]
fn xtime_parses_std_and_extended_units() {
    use xtime::ParseDuration as p;
    assert_eq!(p("90s").unwrap().D(), std::time::Duration::from_secs(90));
    assert_eq!(p("1h30m").unwrap().D(), std::time::Duration::from_secs(5400));
    assert_eq!(p("1d").unwrap().D(), std::time::Duration::from_secs(86_400));
    assert_eq!(p("2w").unwrap().D(), std::time::Duration::from_secs(14 * 86_400));
    assert_eq!(p("1d12h").unwrap().D(), std::time::Duration::from_secs(36 * 3600));
    assert_eq!(p("0").unwrap().D(), std::time::Duration::ZERO);
    assert!(p("0").unwrap().IsZero());
    assert!(!p("1ns").unwrap().IsZero());
}

#[test]
fn xtime_rejects_invalid_and_negative_durations() {
    use xtime::ParseDuration as p;
    assert!(p("").is_err());
    assert!(p("abc").is_err());
    assert!(p("1y").is_err(), "there is no year unit");
    assert!(p("5").is_err(), "unit missing");
    let neg = p("-1d").unwrap_err().to_string();
    assert!(neg.contains("negative duration"), "{neg}");
    assert!(p("-1s").unwrap_err().to_string().contains("negative duration"));
}

#[test]
fn xtime_string_json_yaml_and_serde_roundtrips() {
    let d = xtime::ParseDuration("1d").unwrap();
    assert_eq!(d.String(), "24h0m0s");
    assert_eq!(format!("{d}"), "24h0m0s");
    assert_eq!(format!("{d:?}"), "24h0m0s");
    assert_eq!(d.MarshalYAML(), "24h0m0s");
    assert_eq!(d.MarshalJSON().unwrap(), b"\"24h0m0s\"");
    assert_eq!(serde_json::to_string(&d).unwrap(), "\"24h0m0s\"");
    let back: xtime::Duration = serde_json::from_str("\"2w\"").unwrap();
    assert_eq!(back.D(), std::time::Duration::from_secs(14 * 86_400));
    let from_num: xtime::Duration = serde_json::from_str("1500").unwrap();
    assert_eq!(from_num.D(), std::time::Duration::from_nanos(1500));
    assert!(serde_json::from_str::<xtime::Duration>("\"bogus\"").is_err());
    assert!(serde_json::from_str::<xtime::Duration>("true").is_err());

    let std_d: std::time::Duration = d.into();
    assert_eq!(std_d, std::time::Duration::from_secs(86_400));
    assert_eq!(xtime::Duration::from(std_d), d);
}

#[test]
fn xtime_unmarshal_json_and_yaml_update_in_place() {
    let mut d = xtime::Duration::default();
    d.UnmarshalJSON(b"\"3h\"").unwrap();
    assert_eq!(d.D(), std::time::Duration::from_secs(3 * 3600));
    // an empty string leaves the value alone
    d.UnmarshalJSON(b"\"\"").unwrap();
    assert_eq!(d.D(), std::time::Duration::from_secs(3 * 3600));
    d.UnmarshalJSON(b"42").unwrap();
    assert_eq!(d.D(), std::time::Duration::from_nanos(42));
    // a number that is not a u64 counts as zero
    d.UnmarshalJSON(b"-1").unwrap();
    assert!(d.IsZero());
    assert_eq!(d.UnmarshalJSON(b"[1]").unwrap_err().to_string(), "invalid duration");
    assert!(d.UnmarshalJSON(b"not json").is_err());
    assert!(d.UnmarshalJSON(b"\"nope\"").is_err());

    d.UnmarshalYAML("1w").unwrap();
    assert_eq!(d.D(), std::time::Duration::from_secs(7 * 86_400));
    assert!(d.UnmarshalYAML("x").is_err());
    assert_eq!(d.D(), std::time::Duration::from_secs(7 * 86_400), "a failed parse leaves the value untouched");
}

#[test]
fn seeded_readers_are_deterministic_and_a_zero_seed_is_replaced() {
    let (mut a, mut b) = (randreader::NewSeeded(42), randreader::NewSeeded(42));
    let (mut x, mut y) = (vec![0u8; 100], vec![0u8; 100]);
    a.read_exact(&mut x).unwrap();
    b.read_exact(&mut y).unwrap();
    assert_eq!(x, y);
    let mut c = randreader::NewSeeded(43);
    let mut z = vec![0u8; 100];
    c.read_exact(&mut z).unwrap();
    assert_ne!(x, z);
    // seed 0 would be a fixed point of xorshift: the stream must still move, and be the same every time
    let mut zero = randreader::NewSeeded(0);
    let mut out = vec![0u8; 64];
    zero.read_exact(&mut out).unwrap();
    assert!(out.iter().any(|b| *b != 0));
    let mut again = randreader::NewSeeded(0);
    let mut out2 = vec![0u8; 64];
    again.read_exact(&mut out2).unwrap();
    assert_eq!(out, out2);
}
