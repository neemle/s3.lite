//! trie, words (edit distance), randreader, workers, url escaping, mimedb, xtime.
use s3lite_kernel::domain::kernel::{mimedb, randreader, trie, url, words, workers, xtime};
use std::io::Read;

#[test]
fn trie_insert_counts_unique_keys_and_matches_prefixes_in_order() {
    let mut test_trie = trie::new_trie();
    assert_eq!(test_trie.size(), 0);
    assert!(test_trie.prefix_match("a").is_empty());
    for k in ["apple", "app", "apricot", "banana", "app", ""] {
        test_trie.insert(k);
    }
    // duplicate "app" does not count twice; the empty key is a real key
    assert_eq!(test_trie.size(), 5);
    assert_eq!(test_trie.prefix_match("app"), vec!["app", "apple"]);
    assert_eq!(test_trie.prefix_match("ap"), vec!["app", "apple", "apricot"]);
    assert_eq!(test_trie.prefix_match("b"), vec!["banana"]);
    assert_eq!(test_trie.prefix_match("c"), Vec::<String>::new());
    assert_eq!(test_trie.prefix_match("banana!"), Vec::<String>::new());
    // empty prefix walks everything, the empty key first
    assert_eq!(test_trie.prefix_match(""), vec!["", "app", "apple", "apricot", "banana"]);
    assert!(test_trie.find_node("zzz").is_none());
}

#[test]
fn trie_handles_multibyte_keys_by_char() {
    let mut test_trie = trie::new_trie();
    test_trie.insert("héllo");
    test_trie.insert("hé");
    assert_eq!(test_trie.prefix_match("hé"), vec!["hé", "héllo"]);
    assert_eq!(test_trie.walk(test_trie.root()).len(), 2);
    let node = trie::Node::new_node();
    assert!(test_trie.walk(&node).is_empty());
}

#[test]
fn damerau_levenshtein_distances() {
    use words::damerau_levenshtein_distance as data;
    assert_eq!(data("", ""), 0);
    assert_eq!(data("abc", ""), 3);
    assert_eq!(data("", "abcd"), 4);
    assert_eq!(data("kitten", "sitting"), 3);
    assert_eq!(data("same", "same"), 0);
    // a transposition costs one edit
    assert_eq!(data("ab", "ba"), 1);
    assert_eq!(data("ca", "abc"), 2); // unrestricted variant: ca -> ac -> abc
    assert_eq!(data("héllo", "hello"), 1);
    // symmetric
    assert_eq!(data("listt", "sitl"), data("sitl", "listt"));
}

#[test]
fn randreader_fills_any_length_and_is_not_constant() {
    let mut test_randreader = randreader::new();
    for n in [0usize, 1, 7, 8, 9, 100, 4096] {
        let mut buffer = vec![0u8; n];
        assert_eq!(test_randreader.read(&mut buffer).unwrap(), n);
    }
    let mut items = vec![0u8; 64];
    let mut other_items = vec![0u8; 64];
    test_randreader.read_exact(&mut items).unwrap();
    test_randreader.read_exact(&mut other_items).unwrap();
    assert_ne!(items, other_items);
    assert!(items.iter().any(|x| *x != 0));
    // a clone continues with the same stream
    let mut value = test_randreader.clone();
    let mut x = vec![0u8; 33];
    let mut y = vec![0u8; 33];
    test_randreader.read_exact(&mut x).unwrap();
    value.read_exact(&mut y).unwrap();
    assert_eq!(x, y);
}

#[tokio::test]
async fn randreader_async_read_fills_the_buffer() {
    let mut test_randreader = randreader::new();
    let mut buffer = vec![0u8; 1000];
    tokio::io::AsyncReadExt::read_exact(&mut test_randreader, &mut buffer).await.unwrap();
    assert!(buffer.iter().any(|x| *x != 0));
    let mut empty: [u8; 0] = [];
    assert_eq!(tokio::io::AsyncReadExt::read(&mut test_randreader, &mut empty).await.unwrap(), 0);
}

#[test]
fn workers_new_validates_the_ticket_count() {
    assert_eq!(workers::new(0u64).unwrap_err().to_string(), "n must be > 0");
    // an unsigned value that does not fit i64
    assert_eq!(workers::new(u64::MAX).unwrap_err().to_string(), "n must be > 0");
    let w = workers::new(3u64).unwrap();
    assert_eq!(w.size(), 3);
    assert_eq!(format!("{w:?}"), "Workers{size: 3}");
}

#[tokio::test]
async fn workers_take_give_wait_and_try_take() {
    let w = std::sync::Arc::new(workers::new(2u64).unwrap());
    w.take().await;
    assert!(w.try_take());
    assert!(!w.try_take(), "both tickets are out");
    // Take blocks until a ticket comes back
    let blocked = {
        let w = w.clone();
        tokio::spawn(async move { w.take().await })
    };
    tokio::task::yield_now().await;
    assert!(!blocked.is_finished());
    w.give();
    blocked.await.unwrap();
    // Wait returns only once every ticket is back
    let waiter = {
        let w = w.clone();
        tokio::spawn(async move { w.wait().await })
    };
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(!waiter.is_finished());
    w.give();
    w.give();
    waiter.await.unwrap();
}

#[test]
fn workers_give_without_take_panics() {
    let w = workers::new(1u64).unwrap();
    let message = s3lite_testkit::catch_panic(|| w.give()).unwrap_err();
    assert_eq!(message, "Wait and Give mismatch");
}

#[test]
fn url_unescape_decodes_percent_sequences_and_plus_only_for_queries() {
    assert_eq!(url::query_unescape("a%20b+c%2F").unwrap(), "a b c/");
    assert_eq!(url::path_unescape("a%20b+c%2f").unwrap(), "a b+c/");
    assert_eq!(url::path_unescape("").unwrap(), "");
    assert_eq!(url::path_unescape("plain").unwrap(), "plain");
    // invalid UTF-8 produced by the escapes is replaced, not rejected
    assert_eq!(url::path_unescape("%ff").unwrap(), "\u{fffd}");
}

#[test]
fn url_unescape_reports_the_bad_escape() {
    assert_eq!(url::path_unescape("100%").unwrap_err().to_string(), "invalid URL escape \"%\"");
    assert_eq!(url::path_unescape("%4").unwrap_err().to_string(), "invalid URL escape \"%4\"");
    assert_eq!(url::path_unescape("%zz").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(url::query_unescape("ab%g1cd").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
    assert_eq!(url::query_unescape("%1g").unwrap_err().to_string(), "invalid URL escape \"%1g\"");
}

#[test]
fn mimedb_resolves_extensions() {
    assert_eq!(mimedb::type_by_extension(".html"), "text/html");
    assert_eq!(mimedb::type_by_extension("HTML"), "text/html");
    assert_eq!(mimedb::type_by_extension(".PNG"), "image/png");
    assert_eq!(mimedb::type_by_extension("..png"), "application/octet-stream", "only one leading dot is removed");
    assert_eq!(mimedb::type_by_extension(""), "application/octet-stream");
    assert_eq!(mimedb::type_by_extension(".definitely-unknown"), "application/octet-stream");
}

#[test]
fn xtime_parses_std_and_extended_units() {
    use xtime::parse_duration as part;
    assert_eq!(part("90s").unwrap().std_duration(), std::time::Duration::from_secs(90));
    assert_eq!(part("1h30m").unwrap().std_duration(), std::time::Duration::from_secs(5400));
    assert_eq!(part("1d").unwrap().std_duration(), std::time::Duration::from_secs(86_400));
    assert_eq!(part("2w").unwrap().std_duration(), std::time::Duration::from_secs(14 * 86_400));
    assert_eq!(part("1d12h").unwrap().std_duration(), std::time::Duration::from_secs(36 * 3600));
    assert_eq!(part("0").unwrap().std_duration(), std::time::Duration::ZERO);
    assert!(part("0").unwrap().is_zero());
    assert!(!part("1ns").unwrap().is_zero());
}

#[test]
fn xtime_rejects_invalid_and_negative_durations() {
    use xtime::parse_duration as part;
    assert!(part("").is_err());
    assert!(part("abc").is_err());
    assert!(part("1y").is_err(), "there is no year unit");
    assert!(part("5").is_err(), "unit missing");
    let neg = part("-1d").unwrap_err().to_string();
    assert!(neg.contains("negative duration"), "{neg}");
    assert!(part("-1s").unwrap_err().to_string().contains("negative duration"));
}

#[test]
fn seeded_readers_are_deterministic_and_a_zero_seed_is_replaced() {
    let (mut seeded, mut second) = (randreader::new_seeded(42), randreader::new_seeded(42));
    let (mut x, mut y) = (vec![0u8; 100], vec![0u8; 100]);
    seeded.read_exact(&mut x).unwrap();
    second.read_exact(&mut y).unwrap();
    assert_eq!(x, y);
    let mut other_seeded = randreader::new_seeded(43);
    let mut z = vec![0u8; 100];
    other_seeded.read_exact(&mut z).unwrap();
    assert_ne!(x, z);
    // seed 0 would be a fixed point of xorshift: the stream must still move, and be the same every time
    let mut zero = randreader::new_seeded(0);
    let mut out = vec![0u8; 64];
    zero.read_exact(&mut out).unwrap();
    assert!(out.iter().any(|second| *second != 0));
    let mut again = randreader::new_seeded(0);
    let mut out2 = vec![0u8; 64];
    again.read_exact(&mut out2).unwrap();
    assert_eq!(out, out2);
}
