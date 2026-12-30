"""Reference generator for judge-v1-fixtures.json (GB-14, design addendum §3).

Test-data tool, not product code: SciPy is the reference for the Mann-Whitney U
p-values (AC-GB14-1); the per-metric rules are written here a second time, apart
from judge.ts, so the TypeScript judge, the cx-cli judge and a future backend
judge all check against the same expected results.

Run (from the repository root):
  uv run --with scipy==1.18.1 --with numpy python \
    libs/olly/deployments/tools/judge-v1-reference.py \
    > libs/olly/deployments/src/lib/expert/model/judge-v1-fixtures.json && \
  npx prettier --write libs/olly/deployments/src/lib/expert/model/judge-v1-fixtures.json
"""

import json
import math
import sys

import numpy as np
from scipy.stats import mannwhitneyu
import scipy

SPEC = "judge-v1"
THRESHOLDS = {
    "confidence": 0.98,
    "minSamples": 10,
    "minRequests": 100,
    "errorRate": {"minDeltaPp": 0.5, "minRelative": 0.2},
    "p95": {"minDeltaMs": 20, "minRelative": 0.1},
    "throughput": {"maxRelative": -0.3},
}
METRICS = ["errorRate", "p95", "throughput"]
ALTERNATIVE = {"errorRate": "greater", "p95": "greater", "throughput": "less"}
SAMPLE_KEY = {"errorRate": "errorRatePct", "p95": "p95Ms", "throughput": "requestsPerSecond"}


def mwu(x, y, alternative):
    res = mannwhitneyu(x, y, alternative=alternative, method="asymptotic", use_continuity=True)
    return float(res.statistic), float(res.pvalue)


def finite(values):
    return [v for v in values if v is not None and math.isfinite(v)]


def mean(values):
    return sum(values) / len(values)


def judge_metric(metric, baseline, candidate):
    b = finite(baseline[SAMPLE_KEY[metric]])
    c = finite(candidate[SAMPLE_KEY[metric]])
    t = THRESHOLDS
    if (
        len(b) < t["minSamples"]
        or len(c) < t["minSamples"]
        or baseline["requests"] < t["minRequests"]
        or candidate["requests"] < t["minRequests"]
    ):
        return {"result": "noData"}
    _, p = mwu(c, b, ALTERNATIVE[metric])
    bm, cm = mean(b), mean(c)
    delta = cm - bm
    rel = (delta / bm) if bm != 0 else (math.inf if delta > 0 else (-math.inf if delta < 0 else 0.0))
    if metric == "errorRate":
        beyond = delta >= t["errorRate"]["minDeltaPp"] and rel >= t["errorRate"]["minRelative"]
    elif metric == "p95":
        beyond = delta >= t["p95"]["minDeltaMs"] and rel >= t["p95"]["minRelative"]
    else:
        beyond = rel <= t["throughput"]["maxRelative"]
    significant = p < 1 - t["confidence"]
    result = "fail" if significant and beyond else "warn" if significant else "pass"
    return {"result": result, "p": p}


def overall(results):
    if not results:
        return "inconclusive"
    if any(r == "fail" for r in results):
        return "fail"
    if 2 * sum(1 for r in results if r == "noData") >= len(results):
        return "inconclusive"
    return "pass"


rng = np.random.default_rng(20261228)


def series(n, centre, spread, decimals=3, floor=0.0):
    return [round(max(floor, float(v)), decimals) for v in rng.normal(centre, spread, n)]


def side(n, err, err_sd, p95, p95_sd, rps, rps_sd, requests=None):
    rps_values = series(n, rps, rps_sd, 3, 0.0)
    return {
        "requests": requests if requests is not None else int(round(sum(rps_values) * 60)),
        "errorRatePct": series(n, err, err_sd, 3, 0.0),
        "p95Ms": series(n, p95, p95_sd, 1, 0.0),
        "requestsPerSecond": rps_values,
    }


def case(name, note, baseline, candidate):
    metrics = {m: judge_metric(m, baseline, candidate) for m in METRICS}
    return {
        "name": name,
        "note": note,
        "input": {"baseline": baseline, "candidate": candidate},
        "expected": {
            "metrics": {m: r["result"] for m, r in metrics.items()},
            "p": {m: r["p"] for m, r in metrics.items() if "p" in r},
            "overall": overall([r["result"] for r in metrics.values()]),
        },
    }


cases = []
cases.append(case("normal", "same distribution on both sides: all pass",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(30, 0.3, 0.1, 290, 10, 20, 2)))
cases.append(case("regression", "error rate 0.3 % -> 2.1 %: error rate fails",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(30, 2.1, 0.3, 292, 10, 20, 2)))
cases.append(case("effect-floor-error-rate", "significant but +0.2 pp: warn, not fail (AC-GB14-2)",
                  side(30, 0.3, 0.03, 288, 10, 20, 2), side(30, 0.5, 0.03, 288, 10, 20, 2)))
cases.append(case("p95-regression", "p95 +40 ms (+14 %): fails",
                  side(30, 288, 0, 288, 8, 20, 2) | {"errorRatePct": series(30, 0.3, 0.1)},
                  side(30, 0.3, 0.1, 328, 8, 20, 2)))
cases.append(case("p95-small-shift", "p95 +10 ms, significant, below floor: warn",
                  side(30, 0.3, 0.1, 288, 3, 20, 2), side(30, 0.3, 0.1, 298, 3, 20, 2)))
cases.append(case("throughput-drop", "throughput -50 %: fails",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(30, 0.3, 0.1, 288, 10, 10, 1)))
cases.append(case("throughput-small-drop", "throughput -10 %, significant: warn",
                  side(30, 0.3, 0.1, 288, 10, 20, 0.5), side(30, 0.3, 0.1, 288, 10, 18, 0.5)))
cases.append(case("throughput-rise", "throughput +100 %: the one-sided test passes throughput",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(30, 0.3, 0.1, 288, 10, 40, 2)))
cases.append(case("few-minutes", "8 of 10 minutes on the new side: every metric no data, inconclusive (AC-GB14-3)",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(8, 0.3, 0.1, 288, 10, 20, 2)))
cases.append(case("few-requests", "fewer than 100 requests on the new side: inconclusive",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), side(30, 0.3, 0.1, 288, 10, 0.05, 0.01)))
one_gap = side(30, 0.3, 0.1, 290, 10, 20, 2)
one_gap["p95Ms"] = [None] * 25 + one_gap["p95Ms"][:5]
cases.append(case("one-metric-no-data", "p95 has 5 minutes: p95 no data, 1 of 3 < 50 %: pass",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), one_gap))
two_gaps = side(30, 0.3, 0.1, 290, 10, 20, 2)
two_gaps["p95Ms"] = [None] * 30
two_gaps["errorRatePct"] = [None] * 26 + two_gaps["errorRatePct"][:4]
cases.append(case("two-metrics-no-data", "2 of 3 metrics no data (>= 50 %): inconclusive",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), two_gaps))
two_gaps_fail = dict(two_gaps)
two_gaps_fail["requestsPerSecond"] = series(30, 5, 0.5)
two_gaps_fail["requests"] = int(round(sum(two_gaps_fail["requestsPerSecond"]) * 60))
cases.append(case("fail-beats-no-data", "throughput fails while 2 of 3 have no data: fail wins",
                  side(30, 0.3, 0.1, 288, 10, 20, 2), two_gaps_fail))
zeros_b = side(30, 0, 0, 288, 10, 20, 2)
zeros_c = side(30, 0, 0, 288, 10, 20, 2)
zeros_c["errorRatePct"] = [0.0] * 18 + [2.0] * 12
cases.append(case("ties-error-rate", "mostly zero error minutes (tie correction): new side has 12 error minutes at 2 % (mean +0.8 pp): fail",
                  zeros_b, zeros_c))
flat = {"requests": 36000, "errorRatePct": [0.0] * 20, "p95Ms": [100.0] * 20, "requestsPerSecond": [30.0] * 20}
cases.append(case("identical", "every sample equal: p = 1, all pass", flat, dict(flat)))
edge_b = {"requests": 36000, "errorRatePct": [2.5] * 20, "p95Ms": [200.0] * 20, "requestsPerSecond": [30.0] * 20}
edge_c = {"requests": 36000, "errorRatePct": [3.0] * 20, "p95Ms": [220.0] * 20, "requestsPerSecond": [21.0] * 20}
cases.append(case("at-the-floors", "exactly +0.5 pp and +20 %, +20 ms and +10 %, -30 %: the floors are inclusive, all fail",
                  edge_b, edge_c))

mwu_cases = []
for name, x, y, alt in [
    ("greater-small", [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], [3, 4, 5, 6, 7, 8, 9, 10, 11, 12], "greater"),
    ("less-small", [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], [3, 4, 5, 6, 7, 8, 9, 10, 11, 12], "less"),
    ("ties", [0, 0, 0, 0, 1, 1, 2, 2, 2, 3, 3], [0, 0, 0, 0, 0, 0, 1, 1, 1, 2], "greater"),
    ("unequal-sizes", series(25, 10, 3), series(12, 8, 3), "greater"),
    ("all-equal", [5] * 12, [5] * 15, "greater"),
    ("far-apart", series(40, 100, 5), series(40, 50, 5), "greater"),
]:
    u, p = mwu(x, y, alt)
    mwu_cases.append({"name": name, "x": x, "y": y, "alternative": alt, "u": u, "p": p})

ORDER = ["healthy", "incomplete", "degraded", "block", "rollback"]
DET = {"pass": "healthy", "fail": "degraded", "inconclusive": "incomplete"}
combine = []
for det in [None, "pass", "fail", "inconclusive"]:
    for olly in [None] + ORDER:
        levels = ([DET[det]] if det else []) + ([olly] if olly else [])
        final = max(levels, key=ORDER.index) if levels else None
        combine.append({"deterministic": det, "olly": olly, "final": final})

M = 60_000
windows = [
    {"name": "sequential", "note": "old version has < 100 requests in the new window: previous 60 min before the deploy",
     "input": {"deployStartMs": 100 * M, "firstTrafficMs": 101 * M, "nowMs": 200 * M, "oldRequestsInNewWindow": 40},
     "expected": {"mode": "sequential", "candidate": [106 * M, 136 * M], "baseline": [40 * M, 100 * M]}},
    {"name": "concurrent", "note": "old version still takes >= 100 requests: same minutes",
     "input": {"deployStartMs": 100 * M, "firstTrafficMs": 101 * M, "nowMs": 200 * M, "oldRequestsInNewWindow": 5000},
     "expected": {"mode": "concurrent", "candidate": [106 * M, 136 * M], "baseline": [106 * M, 136 * M]}},
    {"name": "still-early", "note": "now inside the 30 min: the new window ends now",
     "input": {"deployStartMs": 100 * M, "firstTrafficMs": None, "nowMs": 120 * M, "oldRequestsInNewWindow": 0},
     "expected": {"mode": "sequential", "candidate": [105 * M, 120 * M], "baseline": [40 * M, 100 * M]}},
    {"name": "warming-up", "note": "still in the 5 min warm-up: no window yet",
     "input": {"deployStartMs": 100 * M, "firstTrafficMs": None, "nowMs": 103 * M, "oldRequestsInNewWindow": 0},
     "expected": None},
]

json.dump({
    "spec": SPEC,
    "generatedBy": f"tools/judge-v1-reference.py with scipy {scipy.__version__} (mannwhitneyu, method=asymptotic, use_continuity=True)",
    "tolerance": {"p": 1e-6},
    "thresholds": THRESHOLDS,
    "windowRules": {"warmUpMs": 5 * M, "candidateMaxMs": 30 * M, "sequentialBaselineMs": 60 * M, "concurrentMinRequests": 100},
    "rules": {
        "sides": "baseline = old version, candidate = new version; samples are 1-minute buckets",
        "noData": "fewer than minSamples finite samples or fewer than minRequests requests on either side",
        "test": "one-sided Mann-Whitney U of candidate vs baseline: errorRate and p95 'greater', throughput 'less'",
        "significant": "p < 1 - confidence",
        "floors": "on the means: errorRate delta >= minDeltaPp AND relative >= minRelative; p95 delta >= minDeltaMs AND relative >= minRelative; throughput relative <= maxRelative (inclusive)",
        "result": "significant and beyond the floor -> fail; significant only -> warn; else pass",
        "overall": "any fail -> fail; noData >= 50 % of metrics -> inconclusive; else pass",
        "combine": "levels healthy < incomplete < degraded < block < rollback; deterministic pass -> healthy, fail -> degraded, inconclusive -> incomplete; final = max(deterministic, olly)",
    },
    "mannWhitneyU": mwu_cases,
    "cases": cases,
    "combine": combine,
    "windows": windows,
}, sys.stdout, indent=1)
sys.stdout.write("\n")
