//! `judge v1`: the deterministic deployment check of Olly Deployments
//! (CX-79091, design "competitive gaps build" §3, thresholds Q5).
//!
//! Pure: the same inputs give the same result. Every implementation (this
//! CLI, the web judge, the backend verdict engine later) must pass the shared
//! golden fixtures `tests/deployments/golden/judge-v1-fixtures.json`, a copy
//! of cx-web-workspace `libs/olly/deployments/src/lib/expert/model/` (SciPy
//! reference generator `judge-v1-reference.py` next to it).
//!
//! Inputs are 1-minute samples per side (baseline, candidate): error rate in
//! %, p95 in ms and requests per second, plus the requests in the window. The test is a one-sided Mann-Whitney U, normal approximation
//! with tie and continuity correction (SciPy `method="asymptotic"`), at 98 %
//! confidence, plus an effect floor so a tiny but significant change only
//! warns.

use serde::{Deserialize, Serialize};

/// The spec version stored with every result.
pub const SPEC: &str = "judge-v1";

/// Thresholds of judge v1 (design Q5), named as in the fixtures' `thresholds`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    /// 0.98: significant when p < 1 - confidence.
    pub confidence: f64,
    /// Fewer finite samples than this on a side: no data.
    pub min_samples: usize,
    /// Fewer requests than this on a side: no data.
    pub min_requests: f64,
    /// Error rate fails only when its mean rises by at least this many points...
    pub error_rate_min_delta_pp: f64,
    /// ...and by at least this share of the baseline mean.
    pub error_rate_min_relative: f64,
    /// p95 fails only when its mean rises by at least this many ms...
    pub p95_min_delta_ms: f64,
    /// ...and by at least this share of the baseline mean.
    pub p95_min_relative: f64,
    /// Throughput fails only when its mean changes by this share or less (-0.3).
    pub throughput_max_relative: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            confidence: 0.98,
            min_samples: 10,
            min_requests: 100.0,
            error_rate_min_delta_pp: 0.5,
            error_rate_min_relative: 0.2,
            p95_min_delta_ms: 20.0,
            p95_min_relative: 0.1,
            throughput_max_relative: -0.3,
        }
    }
}

/// 1-minute samples of one version over its window (`null` = no value that
/// minute), as in the fixtures: requests in the window, error rate in % per
/// minute, p95 in ms per minute, requests per second per minute.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub requests: f64,
    pub error_rate_pct: Vec<Option<f64>>,
    pub p95_ms: Vec<Option<f64>>,
    pub requests_per_second: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct JudgeInput {
    pub baseline: Side,
    pub candidate: Side,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    ErrorRate,
    P95,
    Throughput,
}

impl Metric {
    pub const ALL: [Metric; 3] = [Metric::ErrorRate, Metric::P95, Metric::Throughput];

    pub fn label(self) -> &'static str {
        match self {
            Metric::ErrorRate => "error rate",
            Metric::P95 => "p95",
            Metric::Throughput => "throughput",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Metric::ErrorRate => " %",
            Metric::P95 => " ms",
            Metric::Throughput => " req/s",
        }
    }

    fn samples(self, side: &Side) -> Vec<f64> {
        let values = match self {
            Metric::ErrorRate => &side.error_rate_pct,
            Metric::P95 => &side.p95_ms,
            Metric::Throughput => &side.requests_per_second,
        };
        values
            .iter()
            .filter_map(|v| v.filter(|v| v.is_finite()))
            .collect()
    }

    /// Which way is worse: errors and latency up, throughput down.
    fn worse(self) -> Alternative {
        match self {
            Metric::Throughput => Alternative::Less,
            _ => Alternative::Greater,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MetricResult {
    Pass,
    Warn,
    Fail,
    NoData,
}

impl MetricResult {
    pub fn label(self) -> &'static str {
        match self {
            MetricResult::Pass => "PASS",
            MetricResult::Warn => "WARN",
            MetricResult::Fail => "FAIL",
            MetricResult::NoData => "NO DATA",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    Pass,
    /// Significant but below the effect floor somewhere, nothing failed, no
    /// gap: shown, not failing.
    Warn,
    Fail,
    Inconclusive,
}

impl Overall {
    pub fn as_str(self) -> &'static str {
        match self {
            Overall::Pass => "pass",
            Overall::Warn => "warn",
            Overall::Fail => "fail",
            Overall::Inconclusive => "inconclusive",
        }
    }
}

/// The check of one metric: the means of the samples (error rate in %, p95
/// in ms, throughput in req/s), the one-sided p-value, and the result.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Check {
    pub metric: Metric,
    pub result: MetricResult,
    pub baseline: Option<f64>,
    pub new: Option<f64>,
    pub p: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Judgement {
    pub spec: &'static str,
    pub overall: Overall,
    pub checks: Vec<Check>,
}

impl Judgement {
    pub fn check(&self, metric: Metric) -> Option<&Check> {
        self.checks.iter().find(|c| c.metric == metric)
    }
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

/// The effect floor on the means. A rise from a baseline of 0 is an
/// infinite relative change.
fn beyond_floor(rules: &Rules, metric: Metric, baseline: f64, candidate: f64) -> bool {
    let delta = candidate - baseline;
    let relative = if baseline != 0.0 {
        delta / baseline
    } else if delta > 0.0 {
        f64::INFINITY
    } else if delta < 0.0 {
        f64::NEG_INFINITY
    } else {
        0.0
    };
    match metric {
        Metric::ErrorRate => {
            delta >= rules.error_rate_min_delta_pp && relative >= rules.error_rate_min_relative
        }
        Metric::P95 => delta >= rules.p95_min_delta_ms && relative >= rules.p95_min_relative,
        Metric::Throughput => relative <= rules.throughput_max_relative,
    }
}

/// Judges the candidate (new version) against the baseline with `rules`.
pub fn judge(input: &JudgeInput, rules: &Rules) -> Judgement {
    let (base, cand) = (&input.baseline, &input.candidate);
    let checks: Vec<Check> = Metric::ALL
        .iter()
        .map(|&metric| {
            let b = metric.samples(base);
            let c = metric.samples(cand);
            let (bv, cv) = (mean(&b), mean(&c));
            let enough = b.len() >= rules.min_samples
                && c.len() >= rules.min_samples
                && base.requests >= rules.min_requests
                && cand.requests >= rules.min_requests;
            let (Some(bm), Some(cm), true) = (bv, cv, enough) else {
                return Check {
                    metric,
                    result: MetricResult::NoData,
                    baseline: bv,
                    new: cv,
                    p: None,
                };
            };
            let p = mann_whitney_u(&c, &b, metric.worse());
            let significant = p < 1.0 - rules.confidence;
            let result = match (significant, beyond_floor(rules, metric, bm, cm)) {
                (true, true) => MetricResult::Fail,
                (true, false) => MetricResult::Warn,
                _ => MetricResult::Pass,
            };
            Check {
                metric,
                result,
                baseline: bv,
                new: cv,
                p: Some(p),
            }
        })
        .collect();
    // Strict missing-data rule (28.12): any fail fails; else any metric
    // without data makes the check inconclusive, never a pass.
    let any = |result: MetricResult| checks.iter().any(|c| c.result == result);
    let overall = if any(MetricResult::Fail) {
        Overall::Fail
    } else if checks.is_empty() || any(MetricResult::NoData) {
        Overall::Inconclusive
    } else if any(MetricResult::Warn) {
        Overall::Warn
    } else {
        Overall::Pass
    };
    Judgement {
        spec: SPEC,
        overall,
        checks,
    }
}

/// The alternative hypothesis about the first sample (`x`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alternative {
    /// `x` is stochastically greater than `y`.
    Greater,
    /// `x` is stochastically less than `y`.
    Less,
}

/// One-sided Mann-Whitney U p-value of `x` vs `y`: normal approximation with
/// tie correction and continuity correction, as SciPy
/// `mannwhitneyu(x, y, alternative, method="asymptotic")`. When every value
/// is tied the p-value is 1 (no difference). Empty input gives 1.
pub fn mann_whitney_u(x: &[f64], y: &[f64], alternative: Alternative) -> f64 {
    let n1 = x.len() as f64;
    let n2 = y.len() as f64;
    if x.is_empty() || y.is_empty() {
        return 1.0;
    }
    let mut all: Vec<(f64, bool)> = x
        .iter()
        .map(|&v| (v, true))
        .chain(y.iter().map(|&v| (v, false)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = all.len();
    let mut rank_sum_x = 0.0;
    let mut tie_term = 0.0;
    let mut i = 0;
    while i < n {
        let mut j = i;
        while j + 1 < n && all[j + 1].0 == all[i].0 {
            j += 1;
        }
        // Ranks i+1 ..= j+1 share their mean.
        let rank = (i + j + 2) as f64 / 2.0;
        let t = (j - i + 1) as f64;
        tie_term += t * t * t - t;
        rank_sum_x += rank * all[i..=j].iter().filter(|(_, is_x)| *is_x).count() as f64;
        i = j + 1;
    }
    let u1 = rank_sum_x - n1 * (n1 + 1.0) / 2.0;
    let u = match alternative {
        Alternative::Greater => u1,
        Alternative::Less => n1 * n2 - u1,
    };
    let total = n1 + n2;
    let mu = n1 * n2 / 2.0;
    let variance = n1 * n2 / 12.0 * ((total + 1.0) - tie_term / (total * (total - 1.0)));
    if variance <= 0.0 {
        return 1.0;
    }
    let z = (u - mu - 0.5) / variance.sqrt();
    normal_sf(z)
}

/// Survival function of the standard normal: P(Z > z).
pub fn normal_sf(z: f64) -> f64 {
    0.5 * erfc(z / std::f64::consts::SQRT_2)
}

/// Complementary error function, absolute error below 1e-14: the Taylor
/// series of erf for |x| < 3, a continued fraction (modified Lentz) beyond.
pub fn erfc(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x < 0.0 {
        return 2.0 - erfc(-x);
    }
    if x < 3.0 {
        // erf(x) = 2/sqrt(pi) * sum_k (-1)^k x^(2k+1) / (k! (2k+1))
        let mut term = x;
        let mut sum = x;
        let x2 = x * x;
        let mut k = 0.0;
        loop {
            k += 1.0;
            term *= -x2 / k;
            let add = term / (2.0 * k + 1.0);
            sum += add;
            // `<=` ends the loop at x = 0 (add = sum = 0); the cap bounds it.
            if add.abs() <= 1e-17 * sum.abs() || k >= 200.0 {
                break;
            }
        }
        return 1.0 - sum * 2.0 / std::f64::consts::PI.sqrt();
    }
    // erfc(x) = exp(-x^2)/sqrt(pi) * 1/(x + (1/2)/(x + 1/(x + (3/2)/(x + ...))))
    let tiny = 1e-300;
    let mut f = x;
    let mut c = x;
    let mut d = 0.0;
    for k in 1..500 {
        let a = k as f64 / 2.0;
        d = x + a * d;
        if d.abs() < tiny {
            d = tiny;
        }
        c = x + a / c;
        if c.abs() < tiny {
            c = tiny;
        }
        d = 1.0 / d;
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() < 1e-16 {
            break;
        }
    }
    (-x * x).exp() / std::f64::consts::PI.sqrt() / f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erfc_matches_known_values() {
        // Abramowitz & Stegun table values.
        let cases = [
            (0.0, 1.0),
            (0.5, 0.479_500_122_186_953_5),
            (1.0, 0.157_299_207_050_285_1),
            (2.0, 0.004_677_734_981_047_266),
            (3.0, 2.209_049_699_858_544e-5),
            (4.0, 1.541_725_790_028_002e-8),
            (-1.0, 1.842_700_792_949_715),
        ];
        for (x, want) in cases {
            let got = erfc(x);
            assert!((got - want).abs() < 1e-14, "erfc({x}) = {got}, want {want}");
        }
    }

    #[test]
    fn all_tied_samples_give_p_one() {
        assert_eq!(
            mann_whitney_u(&[0.0; 12], &[0.0; 20], Alternative::Greater),
            1.0
        );
    }
}
