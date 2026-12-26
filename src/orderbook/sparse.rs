use ahash::AHashMap;
use std::collections::BTreeMap;

use crate::timer::HighResolutionTimer;
use crate::types::*;

impl SparseOrderBook {
    pub fn new(tick: u64, base_price: u64, _max_levels: usize, trade_cap: usize) -> Self {
        Self {
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            order_map: AHashMap::with_capacity(1024),
            empty_bid_prices_buf: Vec::with_capacity(64),
            empty_ask_prices_buf: Vec::with_capacity(64),
            total_bid_volume: 0,
            total_ask_volume: 0,
            last_outcome: MatchOutcome::new(trade_cap),
            tick,
            base_price,
            timer: HighResolutionTimer::start(),
            product_id: None,
        }
    }
}

impl OrderBook for SparseOrderBook {
    fn validate(&self, order: &OrderRequest) -> Result<(), OrderBookError> {
        order.validate_identity(
            self.product_id,
            self.order_map.contains_key(&order.order_id),
        )?;
        if order.is_limit() {
            if order.price < self.base_price {
                return Err(OrderBookError::PriceOutOfRange {
                    price: order.price,
                    min_price: self.base_price,
                    max_price: u64::MAX,
                });
            }
            if (order.price - self.base_price) % self.tick != 0 {
                return Err(OrderBookError::PriceNotOnTick {
                    price: order.price,
                    base_price: self.base_price,
                    tick: self.tick,
                });
            }
        }
        Ok(())
    }

    fn grid(&self) -> (u64, u64) {
        (self.base_price, self.tick)
    }

    fn is_empty(&self) -> bool {
        self.order_map.is_empty()
    }

    fn reserve(&mut self, additional: usize) {
        self.order_map.reserve(additional);
    }

    fn restore(&mut self, order: RestingOrder) {
        self.product_id = Some(order.product_id);
        self.add_resting_order(order);
    }

    fn last_outcome(&self) -> &MatchOutcome {
        &self.last_outcome
    }

    fn seed_order(&mut self, order: OrderRequest) -> Result<(), OrderSubmitError> {
        if !order.is_limit() {
            return Err(OrderSubmitError {
                order,
                source: OrderBookError::MarketCannotRest,
            });
        }
        if let Err(source) = self.validate(&order) {
            return Err(OrderSubmitError { order, source });
        }
        self.restore(order.into_resting_order());
        Ok(())
    }

    fn match_order(&mut self, incoming: OrderRequest) -> Result<(), OrderSubmitError> {
        self.last_outcome.reset(0);
        if let Err(source) = self.validate(&incoming) {
            return Err(OrderSubmitError {
                order: incoming,
                source,
            });
        }
        self.product_id = Some(incoming.product_id);
        let mut taker = incoming.into_resting_order();
        #[cfg(feature = "match-timing")]
        {
            self.last_outcome.start_time = self.timer.ns() as u64;
        }

        if taker.is_buy() {
            self.match_buy(&mut taker);
        } else {
            self.match_sell(&mut taker);
        }

        if taker.remaining_quantity > 0 && taker.is_limit() {
            self.add_resting_order(taker);
        }

        #[cfg(feature = "match-timing")]
        {
            self.last_outcome.end_time = self.timer.ns() as u64;
        }
        Ok(())
    }

    fn cancel_order(&mut self, order_id: u64) -> bool {
        let Some(&(buy, price)) = self.order_map.get(&order_id) else {
            return false;
        };
        let ladder = if buy { &mut self.bids } else { &mut self.asks };
        let Some(bucket) = ladder.get_mut(&price) else {
            return false;
        };
        let Some(qty) = bucket.remove_order(order_id) else {
            return false;
        };
        self.order_map.remove(&order_id);
        if buy {
            self.total_bid_volume -= qty;
        } else {
            self.total_ask_volume -= qty;
        }
        if bucket.orders.is_empty() {
            ladder.remove(&price);
        }
        true
    }
}

impl SparseOrderBook {
    fn add_resting_order(&mut self, order: RestingOrder) {
        let is_buy = order.is_buy();
        let price = order.price;

        self.order_map.insert(order.order_id, (is_buy, price));

        let bucket = if is_buy {
            self.total_bid_volume += u64::from(order.remaining_quantity);
            self.bids.entry(price).or_default()
        } else {
            self.total_ask_volume += u64::from(order.remaining_quantity);
            self.asks.entry(price).or_default()
        };

        bucket.orders.push_back(order);
    }

    fn match_buy(&mut self, taker: &mut RestingOrder) {
        self.empty_ask_prices_buf.clear();

        for (&price, bucket) in self.asks.iter_mut() {
            if taker.remaining_quantity == 0 || (taker.is_limit() && taker.price < price) {
                break;
            }

            Self::execute_matching(
                taker,
                bucket,
                true,
                &mut self.last_outcome,
                &mut self.order_map,
                &mut self.total_ask_volume,
                &mut self.total_bid_volume,
            );

            if bucket.orders.is_empty() {
                self.empty_ask_prices_buf.push(price);
            }
        }

        for price in self.empty_ask_prices_buf.drain(..) {
            self.asks.remove(&price);
        }
    }

    fn match_sell(&mut self, taker: &mut RestingOrder) {
        self.empty_bid_prices_buf.clear();

        for (&price, bucket) in self.bids.iter_mut().rev() {
            if taker.remaining_quantity == 0 || (taker.is_limit() && taker.price > price) {
                break;
            }

            Self::execute_matching(
                taker,
                bucket,
                false,
                &mut self.last_outcome,
                &mut self.order_map,
                &mut self.total_ask_volume,
                &mut self.total_bid_volume,
            );

            if bucket.orders.is_empty() {
                self.empty_bid_prices_buf.push(price);
            }
        }

        for price in self.empty_bid_prices_buf.drain(..) {
            self.bids.remove(&price);
        }
    }

    fn execute_matching(
        taker: &mut RestingOrder,
        bucket: &mut OrdersBucket,
        taker_is_buy: bool,
        outcome: &mut MatchOutcome,
        order_map: &mut AHashMap<u64, (bool, u64)>,
        total_ask_volume: &mut u64,
        total_bid_volume: &mut u64,
    ) {
        while taker.remaining_quantity > 0 && !bucket.orders.is_empty() {
            let resting = bucket.orders.front_mut().unwrap();
            let qty = taker.remaining_quantity.min(resting.remaining_quantity);

            taker.remaining_quantity -= qty;
            resting.remaining_quantity -= qty;

            if taker_is_buy {
                *total_ask_volume -= u64::from(qty);
            } else {
                *total_bid_volume -= u64::from(qty);
            }

            outcome.add_trade(Trade {
                product_id: taker.product_id,
                buy_order_id: if taker_is_buy {
                    taker.order_id
                } else {
                    resting.order_id
                },
                sell_order_id: if taker_is_buy {
                    resting.order_id
                } else {
                    taker.order_id
                },
                price: resting.price,
                quantity: qty,
                involves_mock_order: taker.is_mocked_order() || resting.is_mocked_order(),
            });

            if resting.remaining_quantity == 0 {
                let removed = bucket.orders.pop_front().unwrap();
                order_map.remove(&removed.order_id);
            }
        }
    }
}
