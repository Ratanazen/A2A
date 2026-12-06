use neo_a2a::runtime::AppRuntime;
use neo_a2a::ui::run_app;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut project_path: Option<PathBuf> = None;
    let mut data_dir: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--project" if i + 1 < args.len() => {
                project_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--data-dir" if i + 1 < args.len() => {
                data_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--version" => {
                println!("{} {}", neo_a2a::models::APP_NAME, neo_a2a::models::APP_VERSION);
                return;
            }
            _ => {
                i += 1;
            }
        }
    }

    let runtime = AppRuntime::initialize(data_dir.as_deref(), project_path.as_deref())
        .expect("Failed to initialize Neo A2A Desktop runtime");
    let code = run_app(runtime);
    std::process::exit(code);
}
