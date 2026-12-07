mod commands;
mod home;
mod launcher;
mod modules;
#[cfg(unix)]
mod path_posix;
mod path_windows;
mod version;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = commands::run(
        &args,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    std::process::exit(code);
}
