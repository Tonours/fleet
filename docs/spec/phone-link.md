# The link between the phone and the host

What the host, the Rust client, the Android shell and the interface agree on ([ADR 0064](../adr/0064-the-phone-runs-fleet-desktop-over-a-confined-ssh-key.md)). A change here changes all four.

## Keys

| Key | Type | Signs | Its line runs |
| --- | --- | --- | --- |
| everyday | P-256, Android Keystore | while the phone is unlocked | `fleet phone bridge --phone <id> --key everyday` |
| decision | P-256, Android Keystore | after a fingerprint, once per signature. Only a strong biometric opens it, and a new fingerprint ends it | `fleet phone bridge --phone <id> --key decision` |
| enrolling | Ed25519, made by `fleet phone pair` | for two minutes, once | `fleet phone enroll --pairing <id>` |

Each line of `authorized_keys` starts with `restrict,command="..."` with the absolute path of `fleet`, and ends with the comment `fleet-phone:<id>:<key>`. The enrolling line also has `expiry-time`. Fleet reads and writes only lines that have both the comment and its own command. It keeps every other byte, writes a new file with the same mode beside the old one, syncs it, then renames it. It refuses a file that is a link, that another user owns, or that changed since it was read. One lock covers every write of Fleet, and the file is compared again right before the rename.

`phones.json`, in the data folder, keeps the state of each phone: `paired` or `revoked`. It is written first. The bridge reads it when it starts and before each request, so a line that stayed behind opens nothing. It also keeps where the [alerts](#alerts) of a phone go.

## Pairing

1. `fleet phone pair` runs in the owner's terminal only: it asks the daemon through a method with access `owner-terminal`. It shows a QR code and the same text: `fleet-phone:1:` then base64url, without padding, of this JSON:

   ```json
   {"v":1,"pairing":"<id>","name":"<host>","host":"<tailnet name>","port":22,"user":"<user>","hostKeys":["SHA256:..."],"seed":"<base64 of the 32-byte Ed25519 seed>"}
   ```

2. The phone checks the host key against `hostKeys` before it signs, opens a session with the enrolling key, runs `enroll` and sends one line: `{"v":1,"name":"<phone>","everyday":"ecdsa-sha2-nistp256 AAAA...","decision":"ecdsa-sha2-nistp256 AAAA..."}`.
3. The host answers `{"ok":true,"state":"waiting","check":"123456"}`. Both ends compute the check, they do not trust the one received: the first four bytes of the SHA-256 of `fleet-phone-check:1\n<pairing>\n<hostKeys[0]>\n<everyday>\n<decision>\n`, each key as `type base64` without a comment, read as a big-endian integer, modulo 1,000,000, with leading zeros.
4. The owner compares the two numbers, on the phone in their hand, and answers in the same terminal. The two minutes are checked again at that moment. Another answer, a cut or an expiry ends the pairing: the next one needs a new code. The host removes the enrolling line, writes the two others, then sends `{"ok":true,"state":"paired","phone":"<id>"}`. A failure is `{"ok":false,"code":"refused|expired|used|invalid"}`.

The first phone that enrolls takes the pairing: a second one gets `used`. Two equal keys, and a key that `authorized_keys` already has, are `invalid`. The seed never goes in an argument, a log or a file other than the one that `pair` removes when it ends.

`fleet phone list` gives the id, the name and the date of each phone, and `(alerts)` for one that takes them. `fleet phone revoke <id>` marks it revoked and forgets where its alerts go in one write, removes its lines, then ends its SSH connections.

## Bridge

The phone runs the command `local` or `macbook-work`: the source to read. Any other text is refused. The rest is the daemon's own protocol ([protocol](../protocol.md)): one JSON line for each request and for each reply. The bridge reads each line as one strict envelope, `id`, `method` and `params`: a key given twice, another key or text after it is refused. It writes the line it relays from what it read, never the line it got. For the other source it uses the link of the desktop on that host.

| Everyday key | Decision key |
| --- | --- |
| `hello`, every other method that Fleet Desktop calls, the two attachment methods and [`phone-push`](#the-phone-asks) | `hello`, `status`, then one of the decisions |

Decisions: `approve`, `desktop-approve-advice`, `desktop-order` with `act` `start`, `improve` or `abandon`, and `desktop-plan` with `action` `approve`, `authorize` or `abandon`. The everyday key keeps the other acts, `retry`, `suspend`, `resume`, `study` and `dismiss`, and the other actions, `propose`, `modify`, `pause` and `resume`. It gets `{"id":...,"ok":false,"code":"decision_key","error":"..."}` for the decisions. A method off the list gets `forbidden` with either key. A test walks the methods, the acts and the actions of the desktop client: a new one without a class fails it, and an act that the bridge does not know is `forbidden`.

One signature is one decision. A connection opened with the decision key has one bridge: a second one is refused, also at the same time. The bridge takes its slot before it relays the decision, and ends the SSH connection after the reply. A lost reply is read again with the everyday key, as the desktop does.

The everyday key is still the owner. It answers questions, rejects proposals and writes to the Chief, who may then act. The decision key adds a fingerprint to what engages the most. It is not a wall between two people.

A phone has no disk that the host reads, so the bridge takes the attachments, with the limits and the checks of the desktop (`attachments.rs`), for the source `local` only:

- `phone-attachment-save`: `{"operation":"...","files":[{"name":"...","mime":"...","data":"<base64>"}]}` gives `[{"name","mime","size","path"}]`.
- `phone-attachment-read`: `{"path":"..."}` gives the data URL of an image. The desktop and every phone have the same owner, so a conversation shows its images on all of them, whichever sent them. The path must stay under the folder of the attachments.

The bridge puts the id of the phone before `operation`. It never replaces a file: the same operation with the same bytes gives the same reply, with others it is refused. A phone keeps 500 MiB at most.

A request holds 1 MiB at most, and `phone-attachment-save` 42 MiB.

## Alerts

The daemon tells a paired phone how many requests wait for the owner, through a Firebase project of the owner ([ADR 0071](../adr/0071-the-phone-is-alerted-through-the-owners-firebase-project.md)). Two rules shape the rest:

- **A message is a state, never an order.** The app shows a number and opens itself on a tap. It decides nothing, and shows no text that came in a message.
- **Nothing of that project is in the repository or in the APK.** The host gives its options to the phone over SSH.

### Setup on the host

```toml
[firebase]
google_services = "/home/me/.config/fleet/google-services.json"
keychain = "fleet-firebase"
```

- `google_services` is the file that the Firebase console gives for the Android app `com.tonours.fleet.desktop`. Fleet reads four values of it: `project_info.project_id`, `project_info.project_number`, and `client_info.mobilesdk_app_id` and `api_key[0].current_key` of the client with that package. A file that lacks one is refused at load.
- `keychain`, optional, is the keyring item with the JSON key of a service account, as Google gives it: `secret-tool store --label='Fleet Firebase' service fleet-firebase < key.json`. On macOS `security` gives a value of several lines back in hexadecimal, so Fleet also takes the base64 of the file. Its `project_id` has to be the project above, and its `token_uri` `https://oauth2.googleapis.com/token`: Fleet sends nothing to an address that a file gives.

Without the table there is no request to Google and no option for the phone.

The daemon signs a claim with RS256: `iss` the address of the account, `scope` `https://www.googleapis.com/auth/firebase.messaging`, `aud` the token address, one hour. It trades it there for a token, which it keeps in memory until 5 minutes before its end. When it starts, it sends one message with `validate_only` to a topic, so the owner knows that the key, the role and the API are right before any phone is there.

`push` in `fleet status` is `off`, `connecting`, `ready` or `failing: <reason>`. The [reasons](../cli.md#alerts-of-a-phone) are a closed list: they never hold a key, an installation, an address or what Google wrote.

### The phone asks

`phone-push` is for the everyday key and the source `local`, and the bridge answers it itself. It reads `fleet.toml` at each request. An older host answers `forbidden`, and the app then does as without alerts. After any other error the app changes nothing and asks again at its next start.

| The phone sends | Meaning |
| --- | --- |
| `{}` | What are the options? |
| `{"fid":"<id>"}` | Send my alerts here |
| `{"fid":null}` | Send me nothing: the owner refused the notifications, or the phone has no Google Play services |

The reply is always `{"firebase":null}` or:

```json
{"firebase":{"project":"<project id>","sender":"<project number>","app":"<app id>","key":"<API key>"}}
```

`fid` is the Firebase installation id of the app, 1 to 256 printable ASCII characters without a space. Any other key in `params` is refused. The host keeps it with the phone in `phones.json`, for one phone at a time, and drops it when it has no `[firebase]` any more. The app sends it at each start, also when it did not change: this repairs a host that lost it.

### What the daemon sends

```json
{"message":{"fid":"<id>",
  "android":{"priority":"HIGH","collapse_key":"waiting"},
  "data":{"v":"1","phone":"<id of the pairing>","at":"1798646400000","waiting":"6f1c0b52a94e7d38 c07e1f7a5b2d9044"}}}
```

- `waiting` has one opaque id for each request that waits for the owner, the oldest first, separated by a space, and is empty when none waits. These are the questions, the proposals left to the owner, the effects whose outcome is unknown and the orders held for them, by the rules of [Slack](../slack.md#quiet-mute-and-digest) for each, the coordinated silence included. Above 100, the 100 newest go, so that a new request always rings.
- An id stays the same as long as its request waits. It can go away for a while and come back, at the end of a silence or of a pause. A request asked again has another one, and so has an order held for another reason.
- `at` is the time of the state in milliseconds, always more than the one before.
- `phone` is the id that the pairing gave. A phone that was paired again, or with another host, ignores what the former one still sends.
- A test has `"test":"1"` in the place of `waiting`, and the collapse key `test`.
- Every value is a string, as Google wants, and none is a text, a title, a project, a repository or the name of the host.

The daemon looks at what waits every 10 seconds, only while a paired phone takes alerts. For each phone it keeps in memory the last state that Google took and the last 500 ids that went there:

| Change | Sent | Priority |
| --- | --- | --- |
| An id that this phone was not sent yet | At once | `HIGH`: it wakes a phone at rest |
| Any other change | Once the last message is 3 minutes old | `NORMAL`: it only tidies |
| No change | Nothing | |

What goes is the state of that moment, never a queue of the former ones. The first state after a start of the daemon goes whatever it is: the phone knows the ids that it has seen, and does not ring twice.

| Answer of Google | The daemon |
| --- | --- |
| 200 | Keeps the state as sent, and is `ready` |
| 404 `UNREGISTERED`, 403 `SENDER_ID_MISMATCH` | Takes `fid` away from `phones.json`, if it is still that one. The app gives a new one when it opens |
| 401 | Gets a new token, once, then does as below |
| Any other | Is `failing: <reason>`, and tries again after `Retry-After`, else after 1 minute, then twice as long, 1 hour at most, with the state of then |
| None: no network | Is `failing: Google cannot be reached`, and tries again every minute, with the state of then |

A failure delays no local notice, no Slack message, no request on the socket and not the end of the daemon.

### What each one can do with it

- **Google** learns the project, the installation, when a message goes, how many requests wait and since when.
- **Whoever takes the key of the service account** can ring the phone and clear its notification, nothing else. The account has one role, *Firebase Cloud Messaging API Admin*, in a project that holds nothing else.
- **A process of the same Unix user on the host** can read the keyring, as for the tokens of Slack.

## Rust client

In `app/desktop/src-tauri/src/phone/`, behind the Cargo feature `phone`, without Tauri:

```rust
pub enum Key { Everyday, Decision }
pub enum SignFailure { Locked, Canceled, Invalidated, Unavailable }
pub trait Keys: Send + Sync {
    /// The public point, SEC1 uncompressed: 65 bytes.
    fn public(&self, key: Key) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>>;
    /// An ASN.1 DER ECDSA signature over SHA-256 of `data`. `reason` is shown with the fingerprint.
    fn sign(&self, key: Key, data: Vec<u8>, reason: String) -> BoxFuture<'_, Result<Vec<u8>, SignFailure>>;
}
/// Once, before any other call. `dir` keeps the paired host.
pub fn install(dir: PathBuf, keys: Arc<dyn Keys>) -> Result<(), Failure>;
pub fn status() -> Option<Host>;                                   // Host { name, phone }
pub async fn pair_start(code: String, phone: String) -> Result<Pairing, Failure>; // Pairing { host, check }
pub async fn pair_wait() -> Result<Host, Failure>;
pub fn pair_cancel();
pub fn forget() -> Result<(), Failure>;
```

Once `install` has run, both targets of the client go through the paired host. The public calls of the library (`read`, `feed`, `reviews`, `conversation::exchange`, the attachments) keep their signatures. A decision opens a connection of its own with the decision key, and its `reason` says in French what it decides. It is sent once and never again.

`Failure` gains `Locked`, `Canceled` and `Invalidated`, sent to the interface as `locked`, `canceled` and `invalidated`.

## Android shell

The Tauri plugin `fleet-keys`, in Kotlin, gives `Keys` to Rust. It makes both keys on the first pairing, in StrongBox when the phone has it. Private keys never leave the Keystore.

Tauri commands, on every platform:

| Command | Gives |
| --- | --- |
| `phone_status` | `null` on a computer, else `{"paired":false}` or `{"paired":true,"name":"<host>"}` |
| `phone_scan` | The text of a QR code, or `null` when the owner goes back |
| `phone_pair_start {code}` | `{"host":"...","check":"123456"}` |
| `phone_pair_wait` | `{"name":"..."}` once the owner has confirmed on the host |
| `phone_pair_cancel`, `phone_forget` | Nothing |

They fail with the strings of `Failure`. The six commands of the desktop and `open_web_link` keep their names and their shapes.

### Alerts in the app

The library is `com.google.firebase:firebase-messaging`, alone: no Analytics, no Google plugin for Gradle and no `google-services.json`. The app starts Firebase with the options that the host gave. Once for each process, after the first reply of the host and after a pairing, in the background:

1. It asks `phone-push {}`. Without options, or with `forbidden`, it deletes its installation if it registered one, and ends.
2. On Android 13 and later it asks for the right to notify, if the owner was not asked yet.
3. With that right it registers, waits for its installation id and sends `phone-push {"fid":"..."}`. Without it, or without Google Play services, it deletes its installation if it registered one, and sends `phone-push {"fid":null}`. The second request goes to the host of the first, even when the phone was paired with another one meanwhile.

`phone_forget` removes the ids and the notification. Once a registration under way has ended, it deletes the installation, so the former host gets `UNREGISTERED`, and removes the options.

| The message | The phone |
| --- | --- |
| Another `v`, another `phone`, an `at` that is not after the last one, or another shape | Nothing. An `at` more than 10 minutes behind is taken: the clock of the host went back |
| An id that the phone has not seen. It keeps the last 500 | Rings once: `1 demande t’attend` or `3 demandes t’attendent`, title `Fleet · <host>` |
| No new id | The same notification with the new number, in silence, if it is still there |
| Empty | The notification goes away |
| `test` | Rings: `Les alertes arrivent sur ce téléphone.` It changes neither the ids nor the other notification |

While Fleet is on the screen the phone shows nothing but a test, and the ids count as seen. Opening Fleet takes the notification away. The name of the host comes from the pairing, never from a message.

## Interface

`phone_status` decides, not the user agent. Unpaired, the app shows the pairing alone. Paired, it is Fleet Desktop: the same pages, with 44 px targets, the safe areas of the screen, and the Android back button that closes what is open before it leaves. `canceled` gives the owner back what they were deciding, and `invalidated` says to pair again.

## Limits accepted

- The host trusts the app that pairs to keep the decision key behind the fingerprint. It does not ask Android to prove it.
- A phone taken over while it is unlocked can show one decision and sign another.
- A hostile process of the same Unix user on the host can add its own key.
- Somebody who photographs the code can take the pairing first. The numbers then differ, and the owner starts again.
- An alert needs the host awake and on the internet, and the phone on the internet. Only the host that the phone is paired with sends, not its second source.
- After a restart of the phone no alert comes before the first unlock, and after "Force stop" none comes before Fleet is opened. Android lowers the priority of an app whose messages show nothing.
- Google keeps the last state up to four weeks for a phone that is off.
