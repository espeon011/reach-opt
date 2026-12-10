mod instance;
mod model_dfs;
mod model_greedy;
mod model_rpid;
mod solution;

use clap::{Parser, ValueEnum};
use instance::Instance;
use std::path::PathBuf;

#[derive(Clone, Copy, ValueEnum)]
enum Method {
    Greedy,
    Rpid,
    Dfs,
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.to_possible_value().unwrap().get_name())
    }
}

#[derive(Parser)]
#[command(about = "予算制約つき番組選択問題 (合算ユニークリーチ最大化) を貪欲法, RPID, 深さ優先の分枝限定法のいずれかで解く")]
struct Args {
    #[arg(
        long,
        default_value = "./mathematical_modeling_book/data/ch05/individual_reach.parquet",
        help = "個人ごとの CM 接触データ (教科書の individual_reach.parquet と同じ形式)"
    )]
    reach: PathBuf,
    #[arg(
        long,
        default_value = "./data/costs_k10.json",
        help = "予算と番組ごとのコスト"
    )]
    costs: PathBuf,
    #[arg(long, value_enum, default_value_t = Method::Rpid, help = "解法")]
    method: Method,
    #[arg(long, default_value_t = default_threads(), help = "スレッド数 (rpid, dfs)")]
    threads: usize,
    #[arg(long, default_value_t = 60.0, help = "制限時間 [秒] (rpid, dfs)")]
    timelimit: f64,
    #[arg(short, long, help = "ソルバーのログを出す (rpid のみ)")]
    verbose: bool,
}

fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn main() {
    let args = Args::parse();
    let inst = Instance::load(&args.reach, &args.costs).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(1);
    });

    let sol = match args.method {
        Method::Greedy => model_greedy::solve(&inst),
        Method::Rpid => model_rpid::solve(&inst, args.threads, args.timelimit, args.verbose),
        Method::Dfs => model_dfs::solve(&inst, args.threads, args.timelimit),
    };
    sol.print();
}
