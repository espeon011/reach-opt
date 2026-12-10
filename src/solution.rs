use crate::Method;
use crate::instance::Instance;

pub struct Solution {
    pub method: Method,
    pub reach: f64,
    pub bound: Option<f64>,
    pub optimal: Option<bool>,
    pub cost: i64,
    pub budget: i64,
    pub time: f64,
    pub expanded: Option<usize>,
    pub programs: Vec<usize>,
}

impl Solution {
    pub fn new(inst: &Instance, method: Method, selected: &[usize], time: f64) -> Self {
        // 番組番号は 1 始まりで表示する
        let mut programs: Vec<usize> = selected.iter().map(|&j| j + 1).collect();
        programs.sort();
        Solution {
            method,
            reach: inst.reach(selected),
            bound: None,
            optimal: None,
            cost: selected.iter().map(|&j| inst.setting.costs[j]).sum(),
            budget: inst.setting.budget,
            time,
            expanded: None,
            programs,
        }
    }

    pub fn print(&self) {
        println!("method   : {}", self.method);
        println!("reach    : {:.6}", self.reach);
        if let Some(b) = self.bound {
            println!("bound    : {b:.6}");
        }
        if let Some(o) = self.optimal {
            println!("optimal  : {o}");
        }
        println!("cost     : {} / {}", self.cost, self.budget);
        println!("time     : {:.3}s", self.time);
        if let Some(e) = self.expanded {
            println!("expanded : {e}");
        }
        println!("programs : {:?}", self.programs);
    }
}
