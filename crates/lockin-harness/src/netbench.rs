use crate::bench::BenchLine;

pub(crate) fn dns_row() -> BenchLine {
    crate::dns_verdict::row()
}

/// Median extra cost of a bulk allowed flow against sealing that same packet.
pub(crate) fn vpn_row() -> BenchLine {
    let Some(cost) = lockin_netcore::upstream_cost() else {
        return broken("vpn throughput", "10%");
    };
    BenchLine {
        name: "vpn throughput",
        p50_ms: Some(cost.p50),
        p99_ms: Some(cost.p99),
        budget: "10%",
        state: state_for(cost.p50),
    }
}

fn state_for(median: f64) -> &'static str {
    if median >= lockin_netcore::VPN_BUDGET {
        "over"
    } else {
        "ok"
    }
}

pub(crate) fn missed(line: &BenchLine) -> bool {
    line.name == "vpn throughput" && line.state == "over"
}

fn broken(name: &'static str, budget: &'static str) -> BenchLine {
    BenchLine {
        name,
        p50_ms: None,
        p99_ms: None,
        budget,
        state: "bench broken",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_over_median_fails_the_run() {
        let over = BenchLine {
            name: "vpn throughput",
            p50_ms: Some(0.10),
            p99_ms: Some(0.12),
            budget: "10%",
            state: "over",
        };
        let under = BenchLine {
            state: "ok",
            p50_ms: Some(0.09),
            ..over.clone()
        };
        assert!(missed(&over));
        assert!(!missed(&under));
        assert_eq!(state_for(0.10), "over");
        assert_eq!(state_for(0.10 - f64::EPSILON), "ok");
        assert!(!missed(&BenchLine {
            name: "dns verdict",
            state: "over",
            ..over
        }));
    }
}
