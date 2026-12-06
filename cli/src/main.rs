mod commands;
mod version;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (code, out, err) = commands::dispatch(&args);
    if !out.is_empty() {
        print!("{out}");
    }
    if !err.is_empty() {
        eprint!("{err}");
    }
    std::process::exit(code);
}
