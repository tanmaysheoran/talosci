mod codec;
mod device;
mod grouping;
mod history;
mod pipeline;
mod rank_cells;
mod rank_study;
mod rank_vulkan;
mod ranked;
mod stream;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--rank") => rank_study::run(false),
        Some("--history") => rank_study::run(true),
        _ => pipeline::run(),
    }
}
