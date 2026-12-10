use polars::prelude::{DataType, LazyFrame, col, lit};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Deserialize)]
pub struct CostSetting {
    pub budget: i64,
    pub costs: Vec<i64>,
}

#[derive(Clone)]
pub struct Instance {
    // 予算と番組ごとのコスト
    pub setting: CostSetting,
    // パネルの人数
    pub n: usize,
    // 番組 j に接触しうる個人と接触確率 (i, π_ij)
    pub cols: Vec<Vec<(u32, f64)>>,
}

impl Instance {
    // 接触記録 (教科書の individual_reach.parquet) と, コストと予算のファイルから作る
    pub fn load(reach: &Path, costs: &Path) -> Result<Self, String> {
        let text =
            std::fs::read_to_string(costs).map_err(|e| format!("{}: {e}", costs.display()))?;
        let setting: CostSetting =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", costs.display()))?;
        if setting.costs.iter().any(|&x| x <= 0) {
            return Err("コストは正の整数にしてください".into());
        }

        // 教科書と同じく, 学習用データで π_ij = (接触回数) / (番組 j に CM を出した企業数)
        let df = LazyFrame::scan_parquet(reach.to_str().unwrap().into(), Default::default())
            .and_then(|lf| {
                lf.filter(col("is_train").eq(lit(1)))
                    .group_by([col("i"), col("j")])
                    .agg([(col("r").sum().cast(DataType::Float64)
                        / col("k").n_unique().cast(DataType::Float64))
                    .alias("pi")])
                    .collect()
            })
            .map_err(|e| format!("{}: {e}", reach.display()))?;
        let column = |name: &str| -> Vec<u32> {
            let s = df.column(name).unwrap().cast(&DataType::UInt32).unwrap();
            s.u32().unwrap().into_no_null_iter().collect()
        };
        let (persons, programs) = (column("i"), column("j"));
        let probs: Vec<f64> = df
            .column("pi")
            .unwrap()
            .f64()
            .unwrap()
            .into_no_null_iter()
            .collect();

        // 個人 i = 1, ..., n, 番組 j = 1, ..., m を 0 始まりの番号にする
        let n = *persons.iter().max().unwrap() as usize;
        let m = *programs.iter().max().unwrap() as usize;
        if setting.costs.len() != m {
            return Err(format!(
                "コストの数 {} が番組数 {m} と違います",
                setting.costs.len()
            ));
        }
        let mut cols = vec![vec![]; m];
        for t in 0..probs.len() {
            if probs[t] > 0.0 {
                cols[programs[t] as usize - 1].push((persons[t] - 1, probs[t]));
            }
        }
        for c in &mut cols {
            c.sort_by_key(|x| x.0);
        }
        Ok(Instance { setting, n, cols })
    }

    pub fn reach(&self, selected: &[usize]) -> f64 {
        let mut u = vec![1.0; self.n];
        for &j in selected {
            for &(i, p) in &self.cols[j] {
                u[i as usize] *= 1.0 - p;
            }
        }
        let reached: f64 = u.iter().map(|a| 1.0 - a).sum();
        reached / self.n as f64
    }
}
