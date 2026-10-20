//! A bounded authored workload for process-cache memory measurements.
use python_codepoints::{PyString, regex::Regex};
fn main() -> Result<(), String> {
    let count = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "64".into())
        .parse::<usize>()
        .map_err(|e| e.to_string())?;
    let text = PyString::from_points(vec![0xd800, 0xf0000])?;
    for i in 0..count {
        Regex::new(&format!(r"\bprobe{i}"))?.is_match(&text)?;
    }
    println!("{count}");
    Ok(())
}
