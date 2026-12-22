fn main() {
    let values = std::env::args()
        .skip(1)
        .map(|s| s.parse::<u32>())
        .collect::<Result<Vec<_>, _>>();

    if let Ok(v) = values {
        if let [graph, local, remote] = v.as_slice() {
            println!("{}", azsync_core::plan(*graph, *local, *remote));
            return;
        }
    }
    std::process::exit(2)
}
