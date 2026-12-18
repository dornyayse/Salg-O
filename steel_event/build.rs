//! Tells cargo that `STEEL_BUILD` is an input to this crate.
//!
//! `api::build_id` reads it with `option_env!`, which is resolved at **compile** time so
//! the answer travels with the artefact — a Windows .exe on a laptop at a venue still says
//! which commit it came from. Cargo does not know that on its own: nothing in the source
//! changes when the variable does, so with a build cache that survives between runs it
//! would hand back the previous binary and the deployment would report the commit *before*
//! the one it just shipped. Silently, and convincingly.
//!
//! That was harmless while every release compiled from scratch inside its own image. It
//! stopped being harmless when deployments started building on a runner whose `target/`
//! persists — see `deploy.yml`.
fn main() {
    println!("cargo:rerun-if-env-changed=STEEL_BUILD");
}
