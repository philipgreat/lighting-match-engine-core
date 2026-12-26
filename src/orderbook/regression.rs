use crate::protocol::*;
use crate::types::*;
use OrderSide::{Buy, Sell};

fn order(id: u64, side: OrderSide, price: u64, quantity: u32) -> OrderRequest {
    OrderRequest {
        product_id: 7,
        order_id: id,
        side,
        price_type: PriceType::Limit,
        flags: OrderFlags::default(),
        price,
        quantity,
        submit_time: id,
        expire_time: 0,
    }
}

fn books() -> [AnyOrderBook; 2] {
    [
        AnyOrderBook::dense(1, 1, 64, 2),
        AnyOrderBook::sparse(1, 1, 64, 2),
    ]
}

fn volumes(book: &AnyOrderBook) -> (u64, u64) {
    match book {
        AnyOrderBook::Dense(b) => (b.total_bid_volume, b.total_ask_volume),
        AnyOrderBook::Sparse(b) => (b.total_bid_volume, b.total_ask_volume),
    }
}

#[test]
fn cancel_middle_then_sweep_and_reuse_id() {
    for mut b in books() {
        for i in 1..=3 {
            b.match_order(order(i, Sell, 10, 1)).unwrap();
        }
        assert!(b.cancel_order(2));
        assert!(!b.cancel_order(2));
        b.match_order(order(2, Sell, 11, 4)).unwrap();
        b.match_order(order(4, Buy, 10, 2)).unwrap();
        assert_eq!(
            b.last_outcome()
                .trades
                .iter()
                .map(|t| (t.sell_order_id, t.quantity))
                .collect::<Vec<_>>(),
            [(1, 1), (3, 1)]
        );
        assert!(b.cancel_order(2));
        assert!(b.is_empty());
        assert_eq!(volumes(&b), (0, 0));
    }
}

#[test]
fn reject_before_mutation_and_accept_market_without_price() {
    for mut b in books() {
        b.seed_order(order(1, Buy, 10, 2)).unwrap();
        assert_eq!(
            b.match_order(order(1, Sell, 10, 2)).unwrap_err().source,
            OrderBookError::DuplicateId
        );
        assert_eq!(
            b.seed_order(order(1, Sell, 10, 2)).unwrap_err().source,
            OrderBookError::DuplicateId
        );
        let mut bad = order(2, Sell, 10, 2);
        bad.product_id = 8;
        assert_eq!(
            b.match_order(bad).unwrap_err().source,
            OrderBookError::WrongProduct
        );
        assert_eq!(
            b.match_order(order(3, Sell, 10, 0)).unwrap_err().source,
            OrderBookError::ZeroQuantity
        );
        assert_eq!(volumes(&b), (2, 0));
        let mut market = order(4, Sell, 0, 5);
        market.price_type = PriceType::Market;
        assert!(b.seed_order(market.clone()).is_err());
        b.match_order(market).unwrap();
        assert_eq!(b.last_outcome().trades[0].quantity, 2);
        assert!(b.is_empty());
    }
}

#[test]
fn wide_totals_in_continuous_and_auction() {
    for mut b in books() {
        for i in 1..=2 {
            b.seed_order(order(i, Buy, 10, u32::MAX)).unwrap();
        }
        assert_eq!(volumes(&b), (2 * u64::from(u32::MAX), 0));
        assert!(b.cancel_order(1));
        b.match_order(order(3, Sell, 10, u32::MAX)).unwrap();
        assert_eq!(volumes(&b), (0, 0));
    }
    let mut p = CallAuctionPool::new(4);
    for id in 1..=4 {
        p.add_order(order(
            id,
            if id < 3 { Buy } else { Sell },
            u64::MAX,
            u32::MAX,
        ))
        .unwrap();
    }
    assert_eq!(
        p.calculate_match_price_final(1),
        Some((u64::MAX, 2 * u64::from(u32::MAX)))
    );
    assert_eq!(p.execute_auction(1, [0; 16], 7, 0).total_count(), 2);
    assert!(p.order_map.is_empty());
}

#[test]
fn auction_cancel_preserves_fifo_for_equal_timestamps() {
    let mut p = CallAuctionPool::new(4);
    for i in 1..=3 {
        let mut r = order(i, Buy, 10, 1);
        r.submit_time = 1;
        p.add_order(r).unwrap();
    }
    assert!(p.add_order(order(2, Sell, 10, 1)).is_err());
    assert!(!p.cancel_order(&CancelOrder {
        product_id: 8,
        order_id: 1
    }));
    assert!(p.cancel_order(&CancelOrder {
        product_id: 7,
        order_id: 1
    }));
    p.add_order(order(4, Sell, 10, 1)).unwrap();
    assert_eq!(
        p.execute_auction(1, [0; 16], 7, 0).trades[0].buy_order_id,
        2
    );
}

#[test]
fn opening_transfers_partial_and_unmatched_orders_on_offset_grid() {
    use AuctionKind::Opening;
    use MarketPhase::*;
    for book in [
        AnyOrderBook::dense(10, 105, 8, 4),
        AnyOrderBook::sparse(10, 105, 8, 4),
    ] {
        let mut e = EngineState::new([0; 16], 7, book);
        e.transition_to(AuctionOrderEntry(Opening), 0).unwrap();
        let mut bad = order(99, Buy, 105, 1);
        bad.product_id = 8;
        assert!(e.submit_order(bad).is_err());
        assert!(e.submit_order(order(99, Buy, 110, 1)).is_err());
        e.submit_order(order(1, Buy, 105, 5)).unwrap();
        e.submit_order(order(2, Sell, 105, 2)).unwrap();
        e.submit_order(order(3, Sell, 115, 4)).unwrap();
        e.transition_to(AuctionFrozen(Opening), 1).unwrap();
        assert!(e.queue_call_auction_order(order(10, Buy, 115, 1)).is_err());
        e.transition_to(AuctionMatching(Opening), 2).unwrap();
        assert!(e.transition_to(ContinuousTrading, 3).is_err());
        assert!(e.execute_active_auction(1, 3).is_err());
        assert_eq!(
            e.execute_active_auction(10, 3).unwrap().trades[0].price,
            105
        );
        assert!(e.execute_active_auction(10, 3).is_err());
        e.transition_to(ContinuousTrading, 4).unwrap();
        assert_eq!(volumes(&e.order_book), (3, 4));
        assert!(e.submit_order(order(1, Buy, 105, 1)).is_err());
        e.submit_order(order(4, Sell, 105, 3)).unwrap();
        assert_eq!(e.order_book.last_outcome().trades[0].buy_order_id, 1);
        assert!(e.order_book.cancel_order(3));
        assert!(e.order_book.is_empty());
    }
}

#[test]
fn no_cross_opening_and_closing_preserve_remainders() {
    use AuctionKind::*;
    use MarketPhase::*;
    let mut e = EngineState::new_with_market_structure(
        [0; 16],
        7,
        AnyOrderBook::dense(1, 1, 64, 2),
        MarketStructureConfig {
            has_closing_auction: true,
            ..Default::default()
        },
    );
    for (kind, next, id) in [(Opening, ContinuousTrading, 1), (Closing, Closed, 2)] {
        e.transition_to(AuctionOrderEntry(kind), 0).unwrap();
        e.submit_order(order(id, Buy, 10, 1)).unwrap();
        e.transition_to(AuctionFrozen(kind), 1).unwrap();
        e.transition_to(AuctionMatching(kind), 2).unwrap();
        assert_eq!(e.execute_active_auction(1, 3).unwrap().total_count(), 0);
        e.transition_to(next, 4).unwrap();
    }
    assert_eq!(e.auction_remainders.len(), 1);
    assert_eq!(e.auction_remainders[0].order_id, 2);
    assert!(e.order_book.cancel_order(1));
}

#[test]
fn seeded_mixed_stream_has_identical_fills_and_conserves_volume() {
    let [mut a, mut b] = books();
    let mut state = 117u64;
    let mut random = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        state >> 24
    };
    for id in 1u64..=50_000 {
        if random() % 4 == 0 {
            let target = id.saturating_sub(random() % 64);
            assert_eq!(a.cancel_order(target), b.cancel_order(target));
        }
        let side = if random() % 2 == 0 { Buy } else { Sell };
        let mut r = order(id, side, 1 + random() % 64, 1 + (random() % 17) as u32);
        if random() % 11 == 0 {
            r.price_type = PriceType::Market;
            r.price = 0;
        }
        let (bid, ask) = volumes(&a);
        a.match_order(r.clone()).unwrap();
        b.match_order(r.clone()).unwrap();
        assert_eq!(a.last_outcome().trades, b.last_outcome().trades, "id {id}");
        let mut filled = 0;
        for t in &a.last_outcome().trades {
            assert!(t.quantity > 0);
            if r.is_limit() {
                assert!(if r.is_buy() {
                    t.price <= r.price
                } else {
                    t.price >= r.price
                });
            }
            filled += u64::from(t.quantity);
        }
        let left = u64::from(r.quantity) - filled;
        let rest = if r.is_limit() { left } else { 0 };
        assert_eq!(
            volumes(&a),
            if r.is_buy() {
                (bid + rest, ask - filled)
            } else {
                (bid - filled, ask + rest)
            }
        );
        assert_eq!(volumes(&a), volumes(&b));
    }
}

#[test]
fn rejects_cross_product_and_frozen_cancels() {
    use AuctionKind::Opening;
    use MarketPhase::*;
    for b in books() {
        let mut e = EngineState::new([0; 16], 7, b);
        assert!(e.match_order(order(1, Buy, 10, 1)).is_err());
        e.transition_to(AuctionOrderEntry(Opening), 0).unwrap();
        e.submit_order(order(1, Buy, 10, 1)).unwrap();
        let cancel = CancelOrder {
            product_id: 7,
            order_id: 1,
        };
        assert!(!e.cancel_order(&CancelOrder {
            product_id: 8,
            order_id: 1
        }));
        assert!(e.cancel_order(&cancel));
        e.submit_order(order(1, Buy, 10, 1)).unwrap();
        e.transition_to(AuctionFrozen(Opening), 1).unwrap();
        assert!(!e.cancel_order(&cancel));
        e.transition_to(AuctionMatching(Opening), 2).unwrap();
        e.execute_active_auction(1, 3).unwrap();
        e.transition_to(ContinuousTrading, 4).unwrap();
        assert!(!e.cancel_order(&CancelOrder {
            product_id: 8,
            order_id: 1
        }));
        assert!(e.cancel_order(&cancel));
    }
}

#[test]
fn stats_wire_preserves_low_words_and_carries_high_words() {
    let packet = serialize_stats_result(&BroadcastStats {
        instance_tag: [0; 16],
        product_id: 7,
        bids_order_count: 0,
        ask_order_count: 0,
        matched_orders: 0,
        total_received_orders: 0,
        start_time: 0,
        total_bid_volumn: (3u64 << 32) + 1,
        total_ask_volumn: (4u64 << 32) + 2,
    });
    assert!(unpack_message_payload(&packet).is_ok());
    assert_eq!(
        &packet[44..60],
        &[0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4]
    );
}

#[test]
fn request_and_wire_remain_64_bytes() {
    let mut r = order(13, Buy, 25, 16);
    r.flags.is_mock = true;
    let packet = serialize_order(&r);
    assert_eq!(std::mem::size_of_val(&r), 64);
    assert_eq!(packet.len(), 64);
    let (_, payload) = unpack_message_payload(&packet).unwrap();
    assert_eq!(
        serialize_order(&deserialize_order(payload).unwrap()),
        packet
    );
    let mut b = AnyOrderBook::dense(1, 1, 64, 1);
    b.seed_order(r).unwrap();
    b.match_order(order(14, Sell, 25, 1)).unwrap();
    assert_eq!(serialize_match_outcome([0; 16], b.last_outcome())[0][56], 1);
}

#[test]
fn benchmark_excludes_warmup_and_samples_per_request() {
    for b in books() {
        let mut e = EngineState::new([0; 16], 17, b);
        e.transition_to(MarketPhase::ContinuousTrading, 0).unwrap();
        e.load_sample_test_book(8).unwrap();
        let r = crate::stats::benchmark_continuous(&mut e, 8, 5).unwrap();
        assert_eq!((r.orders, r.trades), (20, 10));
        assert_eq!(
            r.samples.len(),
            if cfg!(feature = "match-timing") {
                20
            } else {
                0
            }
        );
        assert_eq!(e.total_received_orders, 40);
        assert_eq!(volumes(&e.order_book), (16, 16));
    }
}
