//! The `fleet-service` command.

use fleet::service::setup::{run_service, service_options};
use std::collections::HashMap;
use std::rc::Rc;

fn main() {
    if cfg!(target_os = "linux") {
        eprintln!("fleet setup: Linux services are not supported yet; nothing was written");
        std::process::exit(1);
    }
    let verb = std::env::args_os()
        .nth(1)
        .map(|arg| arg.to_string_lossy().into_owned());
    let env: HashMap<String, String> = std::env::vars_os()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("fleet setup: {error}");
            std::process::exit(1);
        }
    };
    let local = tokio::task::LocalSet::new();
    let code = local.block_on(&runtime, async {
        let options = service_options(env, Rc::new(|line| println!("{line}")));
        run_service(verb.as_deref(), &options, &|line| eprintln!("{line}")).await
    });
    std::process::exit(code);
}
