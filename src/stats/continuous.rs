use crate::types::{
    EngineState, OrderBook, OrderFlags, OrderRequest, OrderSide, PriceType, SubmitOrderError,
};
use std::time::Instant;

pub struct ContinuousReport {
    pub orders: u64,
    pub trades: u64,
    pub elapsed_ns: u128,
    pub samples: Vec<u64>,
}

// Each cycle replenishes and consumes one unit on each side. Best prices
// and aggregate depth stay fixed. IDs are distinct from seeded orders.
pub fn benchmark_continuous<B: OrderBook>(
    engine: &mut EngineState<B>,
    seed: u32,
    cycles: usize,
) -> Result<ContinuousReport, SubmitOrderError> {
    let (base, tick) = engine.order_book.grid();
    let bid = base + u64::from(seed.saturating_sub(1)) * tick;
    let ask = base + u64::from(seed) * tick;
    let mut id = 2 * u64::from(seed);
    let mut report = ContinuousReport {
        orders: 0,
        trades: 0,
        elapsed_ns: 0,
        samples: Vec::with_capacity(if cfg!(feature = "match-timing") {
            cycles * 4
        } else {
            0
        }),
    };
    for measured in [false, true] {
        let start = Instant::now();
        for _ in 0..cycles {
            use OrderSide::{Buy, Sell};
            for (side, price) in [(Buy, bid), (Sell, bid), (Sell, ask), (Buy, ask)] {
                id += 1;
                let order = OrderRequest {
                    product_id: engine.product_id,
                    side,
                    price,
                    price_type: PriceType::Limit,
                    flags: OrderFlags::default(),
                    quantity: 1,
                    order_id: id,
                    submit_time: id,
                    expire_time: 0,
                };
                #[cfg(feature = "match-timing")]
                let before = Instant::now();
                engine.submit_order(std::hint::black_box(order))?;
                #[cfg(feature = "match-timing")]
                let ns = before.elapsed().as_nanos() as u64;
                let trades = std::hint::black_box(&engine.order_book.last_outcome().trades);
                if measured {
                    report.orders += 1;
                    report.trades += trades.len() as u64;
                    #[cfg(feature = "match-timing")]
                    report.samples.push(ns);
                }
            }
        }
        if measured {
            report.elapsed_ns = start.elapsed().as_nanos().max(1);
        }
    }
    Ok(report)
}
