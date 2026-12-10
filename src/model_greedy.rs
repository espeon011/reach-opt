use crate::Method;
use crate::instance::Instance;
use crate::solution::Solution;
use std::time::Instant;

// 予算に収まる番組のうち, コストあたりのリーチの増分が最大のものを足していく (同点は番号の小さい方)
pub fn solve(inst: &Instance) -> Solution {
    let t0 = Instant::now();
    let mut selected = vec![];
    let costs = &inst.setting.costs;
    let mut left = inst.setting.budget;
    loop {
        let base = inst.reach(&selected);
        let mut best: Option<(usize, f64)> = None;
        for j in (0..costs.len()).filter(|&j| !selected.contains(&j) && costs[j] <= left) {
            let g = (inst.reach(&[selected.as_slice(), &[j]].concat()) - base) / costs[j] as f64;
            if best.is_none_or(|(_, b)| g > b) {
                best = Some((j, g));
            }
        }
        let Some((j, _)) = best else {
            return Solution::new(inst, Method::Greedy, &selected, t0.elapsed().as_secs_f64());
        };
        selected.push(j);
        left -= costs[j];
    }
}
