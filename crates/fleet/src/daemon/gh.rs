use crate::harness::run::{
    READ_COMMAND_BYTES, ReadCommandOptions, read_command_or_partial, read_command_up_to,
};
use crate::time::{iso_string, now_ms, parse_ms};
use std::cell::{Cell, RefCell};

const PAUSE_MS: i64 = 15 * 60_000;
/// How far the clock of this machine can be ahead of the one of GitHub.
const RESET_MARGIN_MS: i64 = 5_000;
/// The longest that Fleet waits, far over what GitHub asks for: a header that makes no
/// sense does not stop it for good.
pub const HORIZON_MS: i64 = 30 * 24 * 3_600_000;
/// The least that GitHub asks to wait for under a secondary limit, when it gives no time.
pub const SECONDARY_MS: i64 = 60_000;
/// What the headers that `gh api -i` prints can take, on top of the body.
pub const HEADER_BYTES: usize = 64 * 1024;

/// The two APIs, which each have a budget of their own.
#[derive(Clone, Copy)]
pub enum Api {
    Graph,
    Rest,
}

/// Told of each error of a reader that keeps no limit itself, with the limit behind it when
/// its headers were read.
type Keeper = Box<dyn Fn(&str, Option<(Api, Limit)>)>;

thread_local! {
    static PAUSED_UNTIL: Cell<i64> = const { Cell::new(0) };
    static RESETS_AT: Cell<i64> = const { Cell::new(0) };
    static SECONDARY_UNTIL: Cell<i64> = const { Cell::new(0) };
    static NO_CALL_UNTIL: Cell<i64> = const { Cell::new(0) };
    /// For each API, when it answers again, if that is not the time for both: its hourly
    /// budget was used up under a secondary limit, or its server was out.
    static USED_UP_UNTIL: Cell<[i64; 2]> = const { Cell::new([0; 2]) };
    static KEEPER: RefCell<Option<Keeper>> = const { RefCell::new(None) };
}

/// Runs `keeper` each time a reader of GitHub that keeps no limit itself meets one, so that
/// the time to wait outlives the daemon.
pub fn kept_by(keeper: impl Fn(&str, Option<(Api, Limit)>) + 'static) {
    KEEPER.set(Some(Box::new(keeper)));
}

/// When GitHub said that the hourly budget comes back.
pub fn resets_at(iso: &str) {
    if let Some(at) = parse_ms(iso) {
        RESETS_AT.set(at);
    }
}

/// The time that GitHub `told` with the limit. Without one, a fixed while, or less when
/// the hourly budget is back before it. Nothing shortens a pause that holds already.
fn pause_end(secondary: bool, told: Option<i64>) -> i64 {
    let now = now_ms();
    let longest = now + PAUSE_MS;
    let told = told.map(|told| told.min(now + HORIZON_MS));
    let until = if secondary {
        let least = told.unwrap_or(now + SECONDARY_MS);
        NO_CALL_UNTIL.set(least.max(NO_CALL_UNTIL.get()));
        let until = told.unwrap_or(longest);
        SECONDARY_UNTIL.set(until.max(SECONDARY_UNTIL.get()));
        until
    } else {
        let back = told.unwrap_or(RESETS_AT.get() + RESET_MARGIN_MS);
        match told {
            _ if back <= now => longest,
            Some(back) => back,
            None => back.min(longest),
        }
    };
    until.max(PAUSED_UNTIL.get())
}

/// Whether the background reads pause. GraphQL serves most of them.
pub fn paused() -> bool {
    paused_on(Api::Graph)
}

/// The same for the ones that call `api` alone.
pub fn paused_on(api: Api) -> bool {
    PAUSED_UNTIL.get().max(USED_UP_UNTIL.get()[api as usize]) > now_ms()
}

/// Whether GitHub asked for no call at all, whoever heard it: unlike the end of an hourly
/// budget, it holds for both APIs.
pub fn secondary() -> bool {
    SECONDARY_UNTIL.get() > now_ms()
}

/// Until when GitHub wants no call at all, whoever heard it: the time it gave, or the least
/// that it asks for. The pause of the background reads can last longer.
pub fn no_call_until() -> Option<i64> {
    Some(NO_CALL_UNTIL.get()).filter(|until| *until > now_ms())
}

pub use crate::config::in_orgs;

/// A GitHub hiccup that one more try usually clears: a server error or a
/// dropped connection, read from gh's stderr, the lines after the one-line
/// command. A command timeout has no stderr and is excluded: retrying it
/// doubles the wait.
pub fn transient(error: &str) -> bool {
    let Some((_, stderr)) = error.split_once('\n') else {
        return false;
    };
    let lower = stderr.to_lowercase();
    [
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        "i/o timeout",
        "connection reset",
        "stream error",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// GitHub was never reached, so asking again now fails the same way. Another
/// host that is out of reach says nothing of GitHub.
pub fn unreachable(error: &str) -> bool {
    error.contains("api.github.com")
        && (error.contains("error connecting to ") || error.contains("dial tcp"))
}

/// A limit that GitHub put on the calls of this account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limit {
    /// When it ends, in milliseconds, if GitHub said it.
    pub back: Option<i64>,
    /// Whether GitHub asks for no call at all until then.
    pub secondary: bool,
    /// Under a secondary limit, when the hourly budget of the API that was asked comes
    /// back, if it is used up too. It says nothing of the other API.
    pub own: Option<i64>,
}

impl Limit {
    /// When one of two APIs can answer again: the first one back, unless GitHub
    /// asked for no call at all. Once that ends, the API with no limit of its own can.
    pub fn or(self, other: Self) -> Self {
        let known = self.back.into_iter().chain(other.back);
        let back = match (self.secondary, other.secondary) {
            (true, false) => return self,
            (false, true) => return other,
            (true, true) => known.max(),
            (false, false) => known.min(),
        };
        Self { back, ..self }
    }
}

/// Whether an error is a limit, and then whether it is a secondary one.
fn limited(error: &str) -> Option<bool> {
    let lower = error.to_lowercase();
    let secondary = lower.contains("secondary rate limit");
    (secondary || lower.contains("api rate limit")).then_some(secondary)
}

/// The limit behind the error of `gh api -i`, with the headers it printed. A time to
/// wait is one, whatever the words that come with it, and it holds for every call: the
/// end of an hourly budget comes in another header. With a server error, it says when the
/// API that was asked is back, and nothing of the account or of the other API.
pub fn limit(error: &str, headers: &str) -> Option<Limit> {
    let number = |name: &str| {
        headers.lines().find_map(|line| {
            let (known, value) = line.split_once(':')?;
            let same = known.trim().eq_ignore_ascii_case(name);
            value.trim().parse::<i64>().ok().filter(|_| same)
        })
    };
    let said = said(error);
    let after = number("retry-after")
        .map(|seconds| now_ms().saturating_add(seconds.max(0).saturating_mul(1000)));
    let used_up = number("x-ratelimit-remaining") == Some(0);
    let many = said.contains("HTTP 429");
    let told = limited(error);
    if told.is_none() && after.is_some() && said.contains("HTTP 5") {
        return Some(Limit {
            back: after,
            ..Limit::default()
        });
    }
    if told.is_none() && !many && !(said.contains("HTTP 403") && after.is_some()) {
        return None;
    }
    let secondary = told == Some(true) || after.is_some() || (many && !used_up);
    let reset = number("x-ratelimit-reset").filter(|_| used_up || !secondary);
    let reset = reset.map(|at| at.saturating_mul(1000).saturating_add(RESET_MARGIN_MS));
    Some(Limit {
        back: if secondary { after } else { reset },
        secondary,
        own: reset.filter(|_| secondary),
    })
}

/// The headers and the body that `gh api -i` printed.
pub fn headed(printed: &str) -> (&str, &str) {
    if !printed.starts_with("HTTP/") {
        return ("", printed);
    }
    let ends = ["\r\n\r\n", "\n\n"].map(|end| Some((printed.find(end)?, end.len())));
    let first = ends.into_iter().flatten().min();
    first.map_or((printed, ""), |(at, end)| {
        (&printed[..at], &printed[at + end..])
    })
}

/// What gh said, without the command that asked.
fn said(error: &str) -> &str {
    error.split_once('\n').map_or(error, |(_, said)| said)
}

/// Whether GitHub refused the login, or what it may read, in an error that is no
/// limit. A plan that lacks a feature refuses nobody.
pub fn denied(error: &str) -> bool {
    let said = said(error);
    let forbidden = said.contains("HTTP 403") && !said.contains("Upgrade to GitHub");
    forbidden || said.contains("HTTP 401") || said.contains("gh auth login")
}

pub fn checked(read: Result<String, String>, log: impl Fn(&str)) -> Result<String, String> {
    if let Err(error) = &read {
        pause(error, None, None, log);
        keep(error, None);
    }
    read
}

/// The same for a call of `api` with `-i`: the headers that came with an error say until
/// when to wait. Gives the body alone.
pub fn checked_on(
    api: Api,
    read: Result<String, (String, String)>,
    log: impl Fn(&str),
) -> Result<String, String> {
    match read {
        Ok(printed) => Ok(headed(&printed).1.to_string()),
        Err((error, printed)) => {
            let met = limit(&error, headed(&printed).0);
            pause(&error, Some(api), met, log);
            keep(&error, met.map(|met| (api, met)));
            Err(error)
        }
    }
}

/// Runs `gh` for a reader that keeps no limit itself. A failure carries what it had printed.
/// One call of `gh api` shows its headers, for the time that comes with an error. Any other
/// command has none to show, and `--paginate` would put the ones of each page in the answer.
pub async fn read(
    gh: &str,
    args: &[String],
    timeout_ms: u64,
    options: &ReadCommandOptions,
    log: impl Fn(&str),
) -> Result<String, (String, String)> {
    let paged = args.iter().any(|arg| arg == "--paginate");
    if args.first().is_none_or(|first| first != "api") || paged {
        let read = read_command_or_partial(gh, args, timeout_ms, Some(options)).await;
        return read.map_err(|(error, partial)| {
            let _ = checked(Err(error.clone()), log);
            (error, partial)
        });
    }
    let api = if args.get(1).is_some_and(|path| path == "graphql") {
        Api::Graph
    } else {
        Api::Rest
    };
    let mut args = args.to_vec();
    args.push("-i".into());
    let most = READ_COMMAND_BYTES + HEADER_BYTES;
    let read = read_command_up_to(gh, &args, timeout_ms, most, Some(options)).await;
    let partial = match &read {
        Err((_, printed)) => headed(printed).1.to_string(),
        Ok(_) => String::new(),
    };
    match checked_on(api, read, log) {
        Ok(body) if body.len() > READ_COMMAND_BYTES => Err((
            format!("{gh} printed over {READ_COMMAND_BYTES} bytes"),
            partial,
        )),
        read => read.map_err(|error| (error, partial)),
    }
}

fn keep(error: &str, met: Option<(Api, Limit)>) {
    KEEPER.with_borrow(|keeper| {
        if let Some(keeper) = keeper {
            keeper(error, met);
        }
    });
}

/// Holds the background reads of `api` alone until then, or for longer if they wait already.
pub fn hold(api: Api, until: i64) {
    let mut held = USED_UP_UNTIL.get();
    held[api as usize] = until.min(now_ms() + HORIZON_MS).max(held[api as usize]);
    USED_UP_UNTIL.set(held);
}

/// Whether an error is of a server that is out, and no limit of the account.
pub fn server_out(error: &str) -> bool {
    said(error).contains("HTTP 5") && limited(error).is_none()
}

/// Pauses the background reads when `error` is a limit of the account, until the time
/// that `limit`, read from its headers, gives. The hourly budget of
/// `api`, when it is used up too, holds the reads of that one alone, and so does the time
/// that comes with a server error. So does the hourly limit of REST, when its end is known:
/// most background reads are GraphQL. The one of GraphQL holds them all.
pub fn pause(error: &str, api: Option<Api>, limit: Option<Limit>, log: impl Fn(&str)) {
    let out = said(error).contains("HTTP 5");
    let server = server_out(error);
    let rest =
        !out && matches!(api, Some(Api::Rest)) && limit.is_some_and(|limit| !limit.secondary);
    if (server || rest)
        && let Some((api, back)) = api.zip(limit.and_then(|limit| limit.back))
    {
        let tripped = !paused_on(api);
        hold(api, back);
        if tripped {
            let why = if server {
                "GitHub is out"
            } else {
                "GitHub API rate limit reached"
            };
            log(&format!(
                "gh: {why}; background reads of the API that was asked pause until {}",
                iso_string(USED_UP_UNTIL.get()[api as usize])
            ));
        }
        return;
    }
    let account = limit.filter(|_| !out);
    let secondary = account.map(|limit| limit.secondary);
    if let Some(secondary) = secondary.or_else(|| limited(error)) {
        let tripped = !paused();
        let until = pause_end(secondary, limit.and_then(|limit| limit.back));
        if let Some((api, own)) = account.and_then(|limit| Some((api?, limit.own?))) {
            hold(api, own);
        }
        PAUSED_UNTIL.set(until);
        if tripped {
            log(&format!(
                "gh: GitHub API rate limit reached; background reads pause until {}",
                iso_string(until)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Api, Limit, PAUSE_MS, PAUSED_UNTIL, RESET_MARGIN_MS, SECONDARY_MS, USED_UP_UNTIL, denied,
        headed, in_orgs, limit, no_call_until, pause, paused, paused_on, resets_at, secondary,
        transient, unreachable,
    };
    use crate::time::{iso_string, now_ms};

    #[test]
    fn a_pause_lasts_as_long_as_github_says_and_the_limit_of_one_api_holds_no_other() {
        let hourly = "gh failed: x\ngh: API rate limit exceeded for user ID 1.";
        let of = |back, secondary| {
            Some(Limit {
                back,
                secondary,
                own: None,
            })
        };
        let start = now_ms();
        let minutes = |count: i64| start + count * 60_000;
        let out = "gh failed: x\ngh: HTTP 503";
        pause(out, None, of(Some(minutes(5)), false), |_| {});
        assert_eq!(
            PAUSED_UNTIL.get(),
            0,
            "a server that is out holds itself alone"
        );
        for (told, until) in [(5, 5), (2, 5)] {
            pause(out, Some(Api::Rest), of(Some(minutes(told)), false), |_| {});
            assert_eq!(USED_UP_UNTIL.get(), [0, minutes(until)]);
            assert!(paused_on(Api::Rest) && !paused());
        }
        assert_eq!(PAUSED_UNTIL.get(), 0);
        USED_UP_UNTIL.set([0; 2]);
        // The hourly limit of REST leaves GraphQL alone.
        pause(hourly, Some(Api::Rest), of(Some(minutes(5)), false), |_| {});
        assert_eq!(USED_UP_UNTIL.get(), [0, minutes(5)]);
        assert!(!paused());
        USED_UP_UNTIL.set([0; 2]);
        // The reset that another read gave can be the one of the hour before.
        resets_at(&iso_string(minutes(2)));
        for (told, until) in [(10, 10), (40, 40), (20, 40)] {
            pause(hourly, None, of(Some(minutes(told)), false), |_| {});
            assert_eq!(PAUSED_UNTIL.get(), minutes(until));
        }
        // A limit that only its headers tell from a secondary one, whatever its words.
        PAUSED_UNTIL.set(0);
        let many = "gh failed: x\ngh: Too many requests (HTTP 429)";
        let reset = minutes(50) / 1000;
        let headers = format!("X-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {reset}");
        pause(many, None, limit(many, &headers), |_| {});
        assert_eq!(PAUSED_UNTIL.get(), reset * 1000 + RESET_MARGIN_MS);
        assert!(!secondary() && no_call_until().is_none());

        // A reader that saw no header knows no time: background reads wait for longer
        // than the least that GitHub asks of a call.
        let words = "gh failed: x\ngh: You have exceeded a secondary rate limit";
        PAUSED_UNTIL.set(0);
        pause(words, None, None, |_| {});
        let least = no_call_until().expect("no call");
        assert!((start + SECONDARY_MS..=now_ms() + SECONDARY_MS).contains(&least));
        assert!(PAUSED_UNTIL.get() >= start + PAUSE_MS);
        pause(words, None, of(Some(minutes(30)), true), |_| {});
        assert_eq!(no_call_until(), Some(minutes(30)));

        // The hourly budget of the API that was asked is used up as well.
        PAUSED_UNTIL.set(0);
        let reset = minutes(45) / 1000;
        let headers =
            format!("Retry-After: 60\r\nX-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {reset}");
        let before = now_ms();
        pause(words, Some(Api::Graph), limit(words, &headers), |_| {});
        let all = PAUSED_UNTIL.get();
        assert!((before + 60_000..=now_ms() + 60_000).contains(&all));
        PAUSED_UNTIL.set(0);
        assert!(paused() && !paused_on(Api::Rest));
        assert_eq!(USED_UP_UNTIL.get(), [reset * 1000 + RESET_MARGIN_MS, 0]);
        assert_eq!(no_call_until(), Some(minutes(30)), "it holds no other API");
    }

    #[test]
    fn a_limit_ends_when_the_headers_of_github_say() {
        let hourly =
            "gh failed: Command failed: gh api x\ngh: API rate limit exceeded for user ID 1.";
        let printed = "HTTP/2.0 403 Forbidden\r\nX-Ratelimit-Remaining: 0\r\nX-Ratelimit-Reset: 1798734243\r\n\r\n{\"a\":\n\n1}";
        let (headers, body) = headed(printed);
        assert_eq!(body, "{\"a\":\n\n1}");
        let told = limit(hourly, headers).expect("a limit");
        assert_eq!(told.back, Some(1_798_734_248_000));
        assert!(!told.secondary);
        // Under a secondary limit, the hourly budget says nothing of its end.
        let secondary = "gh failed: x\ngh: You have exceeded a secondary rate limit";
        let left = "X-Ratelimit-Remaining: 12\nX-Ratelimit-Reset: 1798734243";
        let told = limit(secondary, left).expect("a limit");
        assert_eq!((told.back, told.own, told.secondary), (None, None, true));
        // Used up too, it is the end of its own API alone, whatever the time for every call.
        let own = Some(1_798_734_248_000);
        let told = limit(secondary, headers).expect("a limit");
        assert_eq!((told.back, told.own, told.secondary), (None, own, true));
        let both = format!("{headers}\r\nRetry-After: 90000");
        let before = crate::time::now_ms();
        let told = limit(secondary, &both).expect("a limit");
        assert_eq!((told.own, told.secondary), (own, true));
        assert!(told.back.expect("a time") >= before + 90_000_000);
        let before = crate::time::now_ms();
        let told = limit(secondary, "retry-after: 60").expect("a limit");
        assert!(told.back.expect("a time") >= before + 60_000);
        assert_eq!(
            limit("gh failed: x\ngh: Bad credentials (HTTP 401)", headers),
            None
        );
        for (said, headers) in [
            ("gh: Slow down (HTTP 403)", "retry-after: 60"),
            ("gh: Too many requests (HTTP 429)", ""),
        ] {
            let told = limit(&format!("gh failed: x\n{said}"), headers);
            assert!(told.is_some_and(|told| told.secondary), "{said}");
        }
        // A server that is out says it of itself alone.
        let before = crate::time::now_ms();
        let out = "gh failed: x\ngh: HTTP 503";
        let told = limit(out, "Retry-After: 120").expect("a time to wait");
        assert!(!told.secondary && told.back.expect("a time") >= before + 120_000);
        for (said, headers) in [
            (out, ""),
            (
                "gh failed: x\ngh: Bad credentials (HTTP 401)",
                "Retry-After: 120",
            ),
        ] {
            assert_eq!(limit(said, headers), None, "{said}");
        }
        // The words of the hourly limit do not lift a time that holds for every call.
        let many = "gh failed: x\ngh: API rate limit exceeded (HTTP 429)";
        let told = limit(many, "retry-after: 300").expect("a limit");
        assert!(told.secondary && told.back.is_some());
        let told = limit(many, headers).expect("a limit");
        assert_eq!(
            (told.back, told.secondary),
            (Some(1_798_734_248_000), false)
        );
        assert_eq!(headed("{}"), ("", "{}"));
    }

    #[test]
    fn the_first_api_back_is_asked_unless_github_wants_no_call() {
        let of = |back, secondary| Limit {
            back,
            secondary,
            own: None,
        };
        assert_eq!(
            of(Some(5), false).or(of(Some(9), false)),
            of(Some(5), false)
        );
        assert_eq!(of(Some(5), false).or(of(Some(9), true)), of(Some(9), true));
        assert_eq!(of(Some(9), false).or(of(Some(5), true)), of(Some(5), true));
        assert_eq!(of(Some(5), true).or(of(Some(9), false)), of(Some(5), true));
        assert_eq!(of(Some(5), true).or(of(Some(9), true)), of(Some(9), true));
        assert_eq!(of(Some(5), false).or(Limit::default()), of(Some(5), false));
    }

    #[test]
    fn a_refused_login_is_read_from_what_gh_says() {
        for said in [
            "gh: Bad credentials (HTTP 401)",
            "To get started, run:  gh auth login",
            "gh: Resource protected by organization SAML enforcement. (HTTP 403)",
            "gh: Resource not accessible by personal access token (HTTP 403)",
        ] {
            assert!(denied(&format!("gh failed: x\n{said}")), "{said}");
        }
        for said in [
            "gh: Not Found (HTTP 404)",
            "gh: HTTP 502",
            "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)",
        ] {
            assert!(
                !denied(&format!("gh failed: gh api HTTP 401\n{said}")),
                "{said}"
            );
        }
    }

    #[test]
    fn only_github_out_of_reach_is_an_outage() {
        for said in [
            "error connecting to api.github.com",
            "Post \"https://api.github.com/graphql\": dial tcp: no such host",
        ] {
            assert!(unreachable(said), "{said}");
        }
        for said in [
            "error connecting to git.acme.test",
            "Post \"https://git.acme.test/api/graphql\": dial tcp: no such host",
            "Post \"https://api.github.com/graphql\": HTTP 502",
        ] {
            assert!(!unreachable(said), "{said}");
        }
    }

    #[test]
    fn transient_reads_only_the_stderr_of_gh() {
        let failed = |binary: &str, stderr: &str| {
            format!("{binary} failed: Command failed: {binary} api graphql -f q=x\n{stderr}")
        };
        for stderr in [
            "gh: HTTP 502 \n",
            "gh: HTTP 504",
            "gh: HTTP 500: Something went wrong",
            "Post \"https://api.github.com/graphql\": read tcp: i/o timeout",
            "read: connection reset by peer",
            "stream error: stream ID 1; CANCEL",
        ] {
            assert!(
                transient(&failed("/opt/homebrew/bin/gh", stderr)),
                "{stderr}"
            );
        }
        let odd = "/opt/stream error/bin/gh";
        assert!(!transient(&failed(odd, "gh: Bad credentials (HTTP 401)")));
        assert!(!transient(&format!("{odd} timed out after 60000 ms")));
        assert!(!transient("/opt/homebrew/bin/gh timed out after 60000 ms"));
    }

    #[test]
    fn in_orgs_matches_the_repo_owner_without_case() {
        let orgs = vec!["AcmeCompany".to_string()];
        assert!(in_orgs(&orgs, "acmecompany/api-node-sdk"));
        assert!(in_orgs(&orgs, "AcmeCompany/acmecompany-server"));
        for repo in [
            "Tonours/fleet",
            "hercemer42/canopy",
            "acmecompany-labs/x",
            "x/acmecompany",
            "acmecompany",
        ] {
            assert!(!in_orgs(&orgs, repo), "{repo}");
        }
        assert!(in_orgs(&[], "Tonours/fleet"));
    }
}
