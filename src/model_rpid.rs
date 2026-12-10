use crate::Method;
use crate::instance::Instance;
use crate::solution::Solution;
use fixedbitset::FixedBitSet;
use ordered_float::OrderedFloat;
use rpid::solvers::{self, CabsParameters, SearchParameters};
use rpid::{Bound, Dominance, Dp, OptimizationMode};

type Cost = OrderedFloat<f64>;

// 未決定の番組の順位表 (採用集合 S に対するコストあたりのリーチ増加量の降順)
#[derive(Clone)]
struct Rank {
    gains: Vec<f64>,
    order: Vec<usize>,
    // order の先頭から order[k] までのリーチ増加量とコストの和
    cum_gains: Vec<f64>,
    cum_costs: Vec<i64>,
}

impl Rank {
    fn new(gains: Vec<f64>, cands: impl Iterator<Item = usize>, costs: &[i64]) -> Self {
        let mut v: Vec<(f64, usize)> = cands.map(|j| (gains[j] / costs[j] as f64, j)).collect();
        v.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let order: Vec<usize> = v.iter().map(|x| x.1).collect();
        let (mut cum_gains, mut cum_costs) = (vec![], vec![]);
        let (mut g, mut c) = (0.0, 0);
        for &j in &order {
            g += gains[j];
            c += costs[j];
            cum_gains.push(g);
            cum_costs.push(c);
        }
        Rank {
            gains,
            order,
            cum_gains,
            cum_costs,
        }
    }

    // 先頭の候補を除いた順位表
    fn without_first(&self) -> Self {
        let (g, c) = (self.cum_gains[0], self.cum_costs[0]);
        Rank {
            gains: self.gains.clone(),
            order: self.order[1..].to_vec(),
            cum_gains: self.cum_gains[1..].iter().map(|x| x - g).collect(),
            cum_costs: self.cum_costs[1..].iter().map(|x| x - c).collect(),
        }
    }

    // order の連続ナップサック (容量 b): 上から丸ごと入る k 本を取り, 次の 1 本は入る分だけ取る
    fn knapsack(&self, b: i64) -> f64 {
        let k = self.cum_costs.partition_point(|&c| c <= b);
        let (g0, c0) = match k {
            0 => (0.0, 0),
            _ => (self.cum_gains[k - 1], self.cum_costs[k - 1]),
        };
        if k == self.order.len() {
            return g0;
        }
        let (g, c) = (self.cum_gains[k] - g0, self.cum_costs[k] - c0);
        g0 + g * (b - c0) as f64 / c as f64
    }
}

#[derive(Clone)]
struct Model {
    inst: Instance,
    // 個人 i が接触しうる番組と接触確率 (j, π_ij). cols の転置
    rows: Vec<Vec<(usize, f64)>>,
}

#[derive(Clone)]
struct State {
    accepted: FixedBitSet,
    rejected: FixedBitSet,
    left: i64,
    rank: Rank,
}

impl Model {
    fn new(inst: Instance) -> Self {
        let mut rows = vec![vec![]; inst.n];
        for (j, col) in inst.cols.iter().enumerate() {
            for &(i, p) in col {
                rows[i as usize].push((j, p));
            }
        }
        Model { inst, rows }
    }

    // S に j を加えたときの順位表を, 親の順位表から差分で作る
    //   Δ(l | S + j) = Δ(l | S) - Σ_{i ∈ j の視聴者} u_i π_ij π_il
    fn next_rank(&self, s: &State, j: usize, left: i64) -> Rank {
        let inst = &self.inst;
        let mut gains = s.rank.gains.clone();
        for &(i, p_j) in &inst.cols[j] {
            let i = i as usize;
            let row = &self.rows[i];
            let u: f64 = row
                .iter()
                .filter(|&&(l, _)| s.accepted.contains(l))
                .map(|&(_, p)| 1.0 - p)
                .product();
            let delta = u * p_j;
            for &(l, p) in row {
                gains[l] -= delta * p;
            }
        }
        let cands = s.rank.order[1..]
            .iter()
            .copied()
            .filter(|&l| inst.setting.costs[l] <= left);
        Rank::new(gains, cands, &inst.setting.costs)
    }
}

impl Dp for Model {
    type State = State;
    type CostType = Cost;
    type Label = (usize, bool);

    fn get_target(&self) -> Self::State {
        let inst = &self.inst;
        let setting = &inst.setting;
        let gains: Vec<f64> = (inst.cols.iter())
            .map(|col| col.iter().map(|&(_, p)| p).sum())
            .collect();
        // 予算に収まらない番組は最初から不採用にする
        let mut rejected = FixedBitSet::with_capacity(setting.costs.len());
        rejected.extend((0..setting.costs.len()).filter(|&j| setting.costs[j] > setting.budget));
        let rank = Rank::new(gains, rejected.zeroes(), &setting.costs);
        State {
            accepted: FixedBitSet::with_capacity(setting.costs.len()),
            rejected,
            left: setting.budget,
            rank,
        }
    }

    // 順位表の先頭の番組 j を (1) 採用する / (2) 不採用にする
    fn get_successors(
        &self,
        s: &Self::State,
    ) -> impl IntoIterator<Item = (Self::State, Self::CostType, Self::Label)> {
        let costs = &self.inst.setting.costs;
        let j = s.rank.order[0];
        let gj = OrderedFloat(s.rank.gains[j]);
        let left = s.left - costs[j];
        let mut accepted = s.accepted.clone();
        accepted.insert(j);
        // 採用で予算に収まらなくなった番組は同時に不採用にする
        let mut rejected = s.rejected.clone();
        rejected.extend(
            s.rank.order[1..]
                .iter()
                .copied()
                .filter(|&l| costs[l] > left),
        );
        let accept = State {
            accepted,
            rejected,
            left,
            rank: self.next_rank(s, j, left),
        };
        let mut rejected = s.rejected.clone();
        rejected.insert(j);
        let reject = State {
            accepted: s.accepted.clone(),
            rejected,
            left: s.left,
            rank: s.rank.without_first(),
        };
        [
            (accept, gj, (j, true)),
            (reject, OrderedFloat(0.0), (j, false)),
        ]
    }

    fn get_base_cost(&self, s: &Self::State) -> Option<Self::CostType> {
        s.rank.order.is_empty().then_some(OrderedFloat(0.0))
    }

    fn get_optimization_mode(&self) -> OptimizationMode {
        OptimizationMode::Maximization
    }
}

impl Dominance for Model {
    type State = State;
    type Key = (FixedBitSet, FixedBitSet);

    fn get_key(&self, s: &Self::State) -> Self::Key {
        (s.accepted.clone(), s.rejected.clone())
    }
}

impl Bound for Model {
    type State = State;
    type CostType = Cost;

    fn get_dual_bound(&self, s: &Self::State) -> Option<Self::CostType> {
        Some(OrderedFloat(s.rank.knapsack(s.left)))
    }
}

pub fn solve(inst: &Instance, threads: usize, timelimit: f64, verbose: bool) -> Solution {
    let params = SearchParameters {
        time_limit: Some(timelimit),
        quiet: !verbose,
        ..Default::default()
    };
    // 幅を倍々に広げて根からやり直す回数を減らすため, 初めから広くする
    let cabs = CabsParameters {
        initial_beam_width: 1 << 22,
        ..Default::default()
    };
    let mut solver = solvers::create_parallel_cabs(Model::new(inst.clone()), params, cabs, threads);
    let s = solver.search();
    let selected: Vec<usize> = s.transitions.iter().filter(|t| t.1).map(|t| t.0).collect();
    Solution {
        bound: s.best_bound.map(|b| b.0 / inst.n as f64),
        optimal: Some(s.is_optimal),
        expanded: Some(s.expanded),
        ..Solution::new(inst, Method::Rpid, &selected, s.time)
    }
}
