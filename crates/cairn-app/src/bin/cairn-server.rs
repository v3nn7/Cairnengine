//! Dedicated gameplay executable. Intentionally does not import windowing or rendering code.
#[path = "../net_server.rs"]
mod net_server;
fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    net_server::run(std::env::args().skip(1))
}
