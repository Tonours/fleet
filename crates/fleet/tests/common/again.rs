//! A test that starts its own binary again, to run one test in another process.

/// The arguments that run the test `name` and no other. `module` is the
/// `module_path!()` of that test. The name has to be whole, since `--exact`
/// with a part of it runs nothing and passes: in a group of
/// `scripts/test-crates.mjs` the file comes first.
pub fn only(module: &str, name: &str) -> [String; 2] {
    let test = match module.split_once("::") {
        Some((_, module)) => format!("{module}::{name}"),
        None => name.to_string(),
    };
    ["--exact".to_string(), test]
}
