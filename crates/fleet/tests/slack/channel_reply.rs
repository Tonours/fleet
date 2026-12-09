#[test]
fn chief_channel_replies_count_unicode_words_and_have_a_hard_hundred_word_bound() {
    use unicode_segmentation::UnicodeSegmentation;
    let short = "Une réponse utile, concise et précise.";
    assert_eq!(fleet::daemon::slack::channel_reply(short), short);
    let long = vec!["école"; 125].join(" ");
    let bounded = fleet::daemon::slack::channel_reply(&long);
    assert_eq!(bounded.unicode_words().count(), 100);
    assert!(bounded.ends_with('…'));
}

#[test]
fn channel_reply_never_cuts_a_url_at_the_word_budget() {
    let prefix = vec!["word"; 99].join(" ");
    let link = "https://github.com/owner/repo/pull/42";
    let reply = fleet::daemon::slack::channel_reply(&format!("{prefix} {link}"));
    assert_eq!(reply, format!("{prefix}…"));
    assert_eq!(fleet::daemon::slack::channel_reply(link), link);
}
