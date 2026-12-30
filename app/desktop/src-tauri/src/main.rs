/// macOS corrects what is typed in a web view whatever the fields ask, when the owner has it on for
/// their Mac. Names and commands are typed here: this app alone keeps them as they are.
#[cfg(target_os = "macos")]
fn keep_words_as_typed() {
    use objc2_foundation::{NSUserDefaults, ns_string};
    let defaults = NSUserDefaults::standardUserDefaults();
    for key in [
        ns_string!("WebAutomaticSpellingCorrectionEnabled"),
        ns_string!("WebContinuousSpellCheckingEnabled"),
        ns_string!("WebGrammarCheckingEnabled"),
        ns_string!("NSAutomaticSpellingCorrectionEnabled"),
    ] {
        defaults.setBool_forKey(false, key);
    }
}

fn main() -> tauri::Result<()> {
    // WebKit reads them once, when the first page opens.
    #[cfg(target_os = "macos")]
    keep_words_as_typed();
    fleet_desktop::shell::run()
}
