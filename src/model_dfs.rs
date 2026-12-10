// 深さ優先の分枝限定法.
// Münch, Raach, "An exact solver for submodular knapsack problems" (Computers & Operations Research, 2026)
// の Algorithm 1 に, 論文の高速化 (EP, LE, CR) と, 論文にない「残りの遷移先の打ち切り」を足したもの.
//
// 探索木のノードは採用集合 S と候補 C(S). 遷移先 (子) は C(S) を貪欲順 (コストあたりの増加量の降順) に
// c_1, c_2, ... と並べたときの S + c_k で, その候補は c_{k+1}, ... (c_1, ..., c_k は以後選ばない).
// 上界は RPID のモデルと同じく, 候補の増加量を使った連続ナップサック FKV(S, C) = f(S) + (連続ナップサック).
// 高速化はどれも, 状態での増加量が遷移先での増加量の上界であること (劣モジュラ性) を使う.
//   - EP (Early Pruning): 候補の増加量を親の貪欲順に 1 つずつ求め, FKV が確定した時点で枝刈りを判定する
//   - LE (Lazy Evaluations, 平均の判定規則): コストあたりの上界が (暫定値 - f(S)) / (残り予算) 未満の
//     候補は増加量を求めず, 親での値 (上界) のまま使う
//   - CR (Candidate Reduction): f(c|S) + FKV(S, C - c; 予算 B - w(S) - w_c) <= 暫定値 の c をその先の状態の候補から外す
//   - 残りの遷移先の打ち切り: 遷移先 S + c_k を作る前に FKV(S, {c_k, c_k+1, ...}) が暫定値以下なら,
//     残りの遷移先をまとめて打ち切る. RPID のモデルで c_1, ..., c_{k-1} を不採用にした状態の上界に当たる
// 並列化: 貪欲解を暫定解にしてから, 根から深さ SPLIT のノードの部分木を集め, スレッドが順に取り出して
// 探索する. 暫定値はスレッド間で共有する.
use crate::Method;
use crate::instance::Instance;
use crate::solution::Solution;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

// 候補. g は増加量 f(j|S), または (exact = false なら) その上界
#[derive(Clone, Copy)]
struct Cand {
    g: f64,
    j: usize,
    exact: bool,
}

// 貪欲順に並んだ候補の (増加量, コスト) の累積和. 先頭から k 本の和が g[k], c[k]
struct Prefix {
    g: Vec<f64>,
    c: Vec<i64>,
}

impl Prefix {
    fn new(items: impl Iterator<Item = (f64, i64)>) -> Self {
        let (mut g, mut c) = (vec![0.0], vec![0]);
        for (gi, ci) in items {
            g.push(g.last().unwrap() + gi);
            c.push(c.last().unwrap() + ci);
        }
        Prefix { g, c }
    }

    fn len(&self) -> usize {
        self.c.len() - 1
    }

    // from 本目以降の連続ナップサック (容量 b)
    fn knapsack(&self, from: usize, b: i64) -> f64 {
        let (g0, c0) = (self.g[from], self.c[from]);
        let k = from + self.c[from + 1..].partition_point(|&c| c - c0 <= b);
        let (g, c) = (self.g[k] - g0, self.c[k] - c0);
        if k == self.len() {
            return g;
        }
        let (gn, cn) = (self.g[k + 1] - self.g[k], self.c[k + 1] - self.c[k]);
        g + gn * (b - c) as f64 / cn as f64
    }

    // p 本目を除いた連続ナップサック (容量 b)
    fn knapsack_without(&self, p: usize, b: i64) -> f64 {
        let (gp, cp) = (self.g[p + 1] - self.g[p], self.c[p + 1] - self.c[p]);
        let cum_c = |k: usize| if k > p { self.c[k] - cp } else { self.c[k] };
        let cum_g = |k: usize| if k > p { self.g[k] - gp } else { self.g[k] };
        // cum_c(k) <= b となる最大の k
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if cum_c(mid) <= b {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let next = if lo == p { p + 1 } else { lo };
        if next >= self.len() {
            return cum_g(lo);
        }
        let (gn, cn) = (
            self.g[next + 1] - self.g[next],
            self.c[next + 1] - self.c[next],
        );
        cum_g(lo) + gn * (b - cum_c(lo)) as f64 / cn as f64
    }
}

// f(j|S) = Σ_i u_i π_ij.
// インライン展開されると和がレジスタに載らず遅くなるため, 展開させない
#[inline(never)]
fn gain(col: &[(u32, f64)], u: &[f64]) -> f64 {
    col.iter().map(|&(i, p)| u[i as usize] * p).sum()
}

// スレッド間で共有する暫定解など
struct Shared {
    // 暫定値 (f64 のビット列)
    best: AtomicU64,
    best_selected: Mutex<Vec<usize>>,
    nodes: AtomicUsize,
    timeout: AtomicBool,
}

// 並列化の単位: 浅いノードで止めた部分木
struct Task {
    path: Vec<usize>,
    cands: Vec<Cand>,
    b: i64,
    // 部分木の上界 (祖先での打ち切り判定に使った FKV の最小値)
    ub: f64,
}

struct Search<'a> {
    inst: &'a Instance,
    shared: &'a Shared,
    // u[i] = Π_{j ∈ S} (1 - π_ij)
    u: Vec<f64>,
    // u を戻すための記録 (i, 元の値)
    undo: Vec<(u32, f64)>,
    selected: Vec<usize>,
    fs: f64,
    nodes: usize,
    t0: Instant,
    timelimit: f64,
    // Some(d) なら深さ d のノードを探索せず tasks に積む
    split: Option<usize>,
    tasks: Vec<Task>,
}

impl<'a> Search<'a> {
    fn new(inst: &'a Instance, shared: &'a Shared, timelimit: f64, t0: Instant) -> Self {
        Search {
            inst,
            shared,
            u: vec![1.0; inst.n],
            undo: vec![],
            selected: vec![],
            fs: 0.0,
            nodes: 0,
            t0,
            timelimit,
            split: None,
            tasks: vec![],
        }
    }

    fn cost(&self, j: usize) -> i64 {
        self.inst.setting.costs[j]
    }

    fn ratio(&self, x: &Cand) -> f64 {
        x.g / self.cost(x.j) as f64
    }

    fn best(&self) -> f64 {
        f64::from_bits(self.shared.best.load(Ordering::Relaxed))
    }

    fn update_best(&self) {
        if self.fs <= self.best() {
            return;
        }
        let mut sel = self.shared.best_selected.lock().unwrap();
        if self.fs > self.best() {
            self.shared.best.store(self.fs.to_bits(), Ordering::Relaxed);
            *sel = self.selected.clone();
        }
    }

    fn timeout(&self) -> bool {
        self.shared.timeout.load(Ordering::Relaxed)
    }

    fn add(&mut self, j: usize, gj: f64) {
        for &(i, p) in &self.inst.cols[j] {
            let ui = self.u[i as usize];
            self.undo.push((i, ui));
            self.u[i as usize] = ui * (1.0 - p);
        }
        self.fs += gj;
        self.selected.push(j);
    }

    fn remove(&mut self, j: usize, fs: f64) {
        for _ in 0..self.inst.cols[j].len() {
            let (i, ui) = self.undo.pop().unwrap();
            self.u[i as usize] = ui;
        }
        self.fs = fs;
        self.selected.pop();
    }

    fn insert(&self, v: &mut Vec<Cand>, x: Cand) {
        let r = self.ratio(&x);
        let pos = v.partition_point(|y| {
            let ry = self.ratio(y);
            ry > r || (ry == r && y.j < x.j)
        });
        v.insert(pos, x);
    }

    // 候補の増加量を求めて貪欲順に並べる (EP と LE). 枝刈りが確定したら None.
    // cands は親での値の貪欲順に並んでいる
    fn rank(&self, cands: &[Cand], b: i64) -> Option<Vec<Cand>> {
        let best = self.best();
        let mut v: Vec<Cand> = Vec::with_capacity(cands.len());
        // LE: コストあたりの上界がこれ未満の候補は増加量を求めない
        let lazy_below = if b > 0 {
            (best - self.fs) / b as f64
        } else {
            f64::NEG_INFINITY
        };
        let mut decided = false;
        let mut k = 0;
        while k < cands.len() {
            if self.ratio(&cands[k]) < lazy_below {
                // 以降の候補も上界が閾値未満なので, 上界のまま入れる
                for &y in &cands[k..] {
                    self.insert(&mut v, y);
                }
                k = cands.len();
            } else {
                let j = cands[k].j;
                let g = gain(&self.inst.cols[j], &self.u);
                self.insert(&mut v, Cand { g, j, exact: true });
                k += 1;
            }
            if decided {
                continue;
            }
            // EP: 求めた候補だけで容量が埋まり, 埋めきる候補のコストあたりの増加量が
            // 残りの候補の上界以上なら, FKV は求めた候補だけで決まる
            let next = cands.get(k).map_or(f64::NEG_INFINITY, |y| self.ratio(y));
            let (mut g, mut w) = (0.0, 0);
            for y in &v {
                let c = self.cost(y.j);
                if w + c >= b {
                    if self.ratio(y) >= next {
                        if self.fs + g + y.g * (b - w) as f64 / c as f64 <= best {
                            return None;
                        }
                        // 枝刈りできないと決まったので, 残りは並べるためだけに求める
                        decided = true;
                    }
                    break;
                }
                g += y.g;
                w += c;
            }
        }
        Some(v)
    }

    // b は残りの予算, ub はこの部分木の上界
    fn search(&mut self, cands: &[Cand], b: i64, ub: f64) {
        if self.split == Some(self.selected.len()) {
            self.tasks.push(Task {
                path: self.selected.clone(),
                cands: cands.to_vec(),
                b,
                ub,
            });
            return;
        }
        self.nodes += 1;
        if self.nodes.is_multiple_of(4096) && self.t0.elapsed().as_secs_f64() > self.timelimit {
            self.shared.timeout.store(true, Ordering::Relaxed);
        }
        if self.timeout() {
            return;
        }
        self.update_best();
        let Some(mut v) = self.rank(cands, b) else {
            return;
        };
        let mut prefix = Prefix::new(v.iter().map(|x| (x.g, self.cost(x.j))));
        if self.fs + prefix.knapsack(0, b) <= self.best() {
            return;
        }
        // CR. 論文の Definition 16 は FKV の予算から w_c を引いていないが, Theorem 3 の仮定に合わせて引く
        let best = self.best();
        let mut keep = vec![true; v.len()];
        for p in 0..v.len() {
            let g = match v[p].exact {
                true => v[p].g,
                false => gain(&self.inst.cols[v[p].j], &self.u),
            };
            if self.fs + g + prefix.knapsack_without(p, b - self.cost(v[p].j)) <= best {
                keep[p] = false;
            }
        }
        if keep.contains(&false) {
            v = (v.iter().zip(&keep))
                .filter(|x| *x.1)
                .map(|x| *x.0)
                .collect();
            prefix = Prefix::new(v.iter().map(|x| (x.g, self.cost(x.j))));
        }

        // 論文 (Algorithm 1) どおりのループ.
        // 遷移先を 1 つずつ作り, その状態で上界を求めてから枝刈りする.
        // 下のループとの違いは「追加: 残りの遷移先の打ち切り」がないことだけ.
        // for k in 0..v.len() {
        //     let j = v[k].j;
        //     if self.cost(j) > b {
        //         continue;
        //     }
        //     let left = b - self.cost(j);
        //     let next = v[k + 1..].to_vec();
        //     let gj = match v[k].exact {
        //         true => v[k].g,
        //         false => gain(&self.inst.cols[j], &self.u),
        //     };
        //     let fs = self.fs;
        //     self.add(j, gj);
        //     self.search(&next, left, ub);
        //     self.remove(j, fs);
        //     if self.timeout() {
        //         return;
        //     }
        // }

        // 実際に使う遷移先のループ
        for k in 0..v.len() {
            let j = v[k].j;
            // 追加: 残りの遷移先の打ち切り
            let ub_k = ub.min(self.fs + prefix.knapsack(k, b));
            if k > 0 && ub_k <= self.best() {
                break;
            }
            if self.cost(j) > b {
                continue;
            }
            let left = b - self.cost(j);
            let next = v[k + 1..].to_vec();
            let gj = match v[k].exact {
                true => v[k].g,
                false => gain(&self.inst.cols[j], &self.u),
            };
            let fs = self.fs;
            self.add(j, gj);
            self.search(&next, left, ub_k);
            self.remove(j, fs);
            if self.timeout() {
                return;
            }
        }
    }

    // 貪欲法と同じく, 先頭の遷移先だけをたどって葉まで行き, 暫定解にする
    fn dive(&mut self, cands: &[Cand], b: i64) {
        let mut cands = cands.to_vec();
        let mut b = b;
        while let Some(v) = self.rank(&cands, b) {
            let Some(&x) = v.first() else { break };
            b -= self.cost(x.j);
            cands = (v[1..].iter().copied())
                .filter(|y| self.cost(y.j) <= b)
                .collect();
            self.add(x.j, x.g);
        }
        self.update_best();
        while let Some(&j) = self.selected.last() {
            let fs = self.fs;
            self.remove(j, fs);
        }
        self.fs = 0.0;
    }

    fn run(&mut self, task: &Task) {
        for &j in &task.path {
            let gj = gain(&self.inst.cols[j], &self.u);
            self.add(j, gj);
        }
        if task.ub > self.best() {
            self.search(&task.cands, task.b, task.ub);
        }
        while let Some(&j) = self.selected.last() {
            self.remove(j, 0.0);
        }
    }
}

// 根から深さ SPLIT のノードを並列化の単位にする
const SPLIT: usize = 3;

pub fn solve(inst: &Instance, threads: usize, timelimit: f64) -> Solution {
    let t0 = Instant::now();
    let shared = Shared {
        best: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
        best_selected: Mutex::new(vec![]),
        nodes: AtomicUsize::new(0),
        timeout: AtomicBool::new(false),
    };
    // 根では上界がないので +∞ にして, すべての候補の増加量を求めさせる
    let costs = &inst.setting.costs;
    let budget = inst.setting.budget;
    let cands: Vec<Cand> = (0..costs.len())
        .filter(|&j| costs[j] <= budget)
        .map(|j| Cand {
            g: f64::INFINITY,
            j,
            exact: false,
        })
        .collect();
    // 貪欲解を暫定解にしてから, 浅い部分を探索して部分木を集める
    let mut s = Search::new(inst, &shared, timelimit, t0);
    s.dive(&cands, budget);
    s.split = Some(SPLIT);
    s.search(&cands, budget, f64::INFINITY);
    let tasks = std::mem::take(&mut s.tasks);
    shared.nodes.fetch_add(s.nodes, Ordering::Relaxed);
    // 部分木を順に取り出して探索する
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut s = Search::new(inst, &shared, timelimit, t0);
                while let Some(task) = tasks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    s.run(task);
                    if s.timeout() {
                        break;
                    }
                }
                shared.nodes.fetch_add(s.nodes, Ordering::Relaxed);
            });
        }
    });
    let selected = shared.best_selected.lock().unwrap().clone();
    Solution {
        optimal: Some(!shared.timeout.load(Ordering::Relaxed)),
        expanded: Some(shared.nodes.load(Ordering::Relaxed)),
        ..Solution::new(inst, Method::Dfs, &selected, t0.elapsed().as_secs_f64())
    }
}
