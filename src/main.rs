mod config;
mod orderbook;
mod protocol;
mod stats;
mod system;
mod timer;
mod types;
mod utils;

use std::process::ExitCode;

use crate::orderbook::build_order_book;
use crate::protocol::{
    OrderBookErrorReply, format_order_submit_error_cli, serialize_order_book_error_reply,
};
use crate::stats::{print_centered_line, print_separator, show_result};
use crate::system::{run_demo_session, set_core};
use crate::types::{
    AnyOrderBook, EngineState, MarketPhase, OrderBook, SubmitOrderError, TradingSessionError,
};

use config::get_config;

fn tag_to_u16_array(tag: &str) -> [u8; 16] {
    let mut tag_array = [0u8; 16];
    let bytes = tag.as_bytes();
    let len = std::cmp::min(bytes.len(), 16);
    tag_array[..len].copy_from_slice(&bytes[..len]);
    tag_array
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{}", err);
            ExitCode::from(1)
        }
    }
}

fn handle_submit_error(
    instance_tag_bytes: [u8; 16],
    err: SubmitOrderError,
) -> Box<dyn std::error::Error> {
    match err {
        SubmitOrderError::Continuous(err) => {
            eprintln!("{}", format_order_submit_error_cli(&err));
            let reply = OrderBookErrorReply::from_submit_error(instance_tag_bytes, &err);
            let _encoded_reply = serialize_order_book_error_reply(&reply);
            Box::new(err)
        }
        SubmitOrderError::CallAuction(err) => {
            eprintln!("{}", err);
            Box::new(err)
        }
        SubmitOrderError::InvalidPhase { .. } => {
            eprintln!("{}", err);
            Box::new(err)
        }
    }
}

fn handle_trading_session_error(
    instance_tag_bytes: [u8; 16],
    err: TradingSessionError,
) -> Box<dyn std::error::Error> {
    match err {
        TradingSessionError::Submit(err) => handle_submit_error(instance_tag_bytes, err),
        TradingSessionError::Transition(err) => {
            eprintln!("{}", err);
            Box::new(err)
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "============= BUILD at {}  by {}@{} ====================\n",
        env!("BUILD_TIME"),
        env!("BUILD_USER"),
        env!("BUILD_HOSTNAME")
    );

    println!("Starting Lighting Match Engine Core...");

    // 1. Get configuration
    let app_config = match get_config() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("Configuration Error: {}", e);
            eprintln!(
                "Usage: --name <tag_16_chars_max> --prodid <u16> [--test-order-book-size 10k] [--order-book dense|sparse] [--tick N] [--base-price N] [--max-levels N] [--trade-cap N] [--bench-call-auction] [--bench-call-auction-only]"
            );
            return Err(e.into());
        }
    };

    println!("Configuration Loaded:");
    println!("  Instance Tag: {}", app_config.instance_name);
    println!("  Product ID: {}", app_config.product_id);
    println!("  Order Book: {:?}", app_config.order_book.kind);
    println!(
        "  Order Book Config: tick={} base_price={} max_levels={} trade_cap={}",
        app_config.order_book.tick,
        app_config.order_book.base_price,
        app_config.order_book.max_levels,
        app_config.order_book.trade_cap
    );
    println!(
        "  Test order book size: {} bids and {}  asks repectively",
        app_config.test_order_book_size, app_config.test_order_book_size
    );
    println!(
        "  Call auction benchmark: run={} only={}",
        app_config.run_call_auction_benchmark, app_config.benchmark_only
    );

    print_separator(100);

    if app_config.benchmark_only {
        run_call_auction_benchmark(app_config.order_book.tick.max(1))?;
        return Ok(());
    }

    if !set_core(0) {
        eprintln!("CPU affinity request failed; running without a binding guarantee");
    }
    let tag = tag_to_u16_array(&app_config.instance_name);
    let config = app_config.order_book;
    // The scripted demo uses fixed prices. Keep its remainders out of the benchmark.
    if config.base_price <= 100
        && (100 - config.base_price) % config.tick == 0
        && 10 % config.tick == 0
        && (matches!(config.kind, config::OrderBookKind::Sparse)
            || (110 - config.base_price) / config.tick < config.max_levels as u64)
    {
        let mut demo = EngineState::new(tag, app_config.product_id, build_order_book(config));
        let summary = run_demo_session(&mut demo, config.tick, 1_000, 9_000)
            .map_err(|e| handle_trading_session_error(tag, e))?;
        print_centered_line("Opening call auction", '-', 80);
        show_result(&summary.opening_auction);
    } else {
        println!("Skipping fixed-price auction demo outside configured grid");
    }

    let n = app_config.test_order_book_size;
    let required = (2 * u64::from(n)).max(1);
    if matches!(config.kind, config::OrderBookKind::Dense) && required > config.max_levels as u64 {
        return Err("sample book needs two levels per requested bid/ask pair".into());
    }
    if (required - 1)
        .checked_mul(config.tick)
        .and_then(|v| config.base_price.checked_add(v))
        .is_none()
    {
        return Err("sample book price range overflows u64".into());
    }

    // Dispatch once, outside the measured loop.
    match build_order_book(config) {
        AnyOrderBook::Dense(b) => run_continuous(tag, app_config.product_id, n, b)?,
        AnyOrderBook::Sparse(b) => run_continuous(tag, app_config.product_id, n, b)?,
    }
    if app_config.run_call_auction_benchmark {
        run_call_auction_benchmark(config.tick)?;
    }
    Ok(())
}

fn run_continuous<B: OrderBook>(
    tag: [u8; 16],
    product: u16,
    n: u32,
    book: B,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut engine = EngineState::new(tag, product, book);
    engine.transition_to(MarketPhase::ContinuousTrading, 0)?;
    engine.load_sample_test_book(n)?;
    engine.order_book.reserve(2);
    let report = stats::benchmark_continuous(&mut engine, n, 500)
        .map_err(|err| handle_submit_error(tag, err))?;
    println!(
        "Measured {} submissions, {} trades, elapsed {} ns",
        report.orders, report.trades, report.elapsed_ns
    );
    println!(
        "{:.0} orders/sec, {:.0} trades/sec",
        report.orders as f64 * 1e9 / report.elapsed_ns as f64,
        report.trades as f64 * 1e9 / report.elapsed_ns as f64
    );
    if let Some(stats) = stats::calculate_perf(&report.samples) {
        println!("Submit latency (ns per request, including non-fills)");
        stats::print_stats_table(&stats);
        stats::save_perf_to_file(&report.samples)?;
    } else {
        println!("Throughput only. Enable match-timing for submit latency samples.");
    }
    Ok(())
}

fn run_call_auction_benchmark(price_tick: u64) -> Result<(), Box<dyn std::error::Error>> {
    const ORDER_COUNT_PER_SIDE: usize = 2_000;
    const ITERATIONS: usize = 200;

    let (concentrated_bench, distributed_bench) =
        stats::benchmark_call_auction_profiles(ORDER_COUNT_PER_SIDE, ITERATIONS, price_tick);
    let output_path = stats::save_call_auction_benchmark_to_file(
        ORDER_COUNT_PER_SIDE,
        ITERATIONS,
        price_tick,
        concentrated_bench,
        distributed_bench,
    )?;

    print_centered_line("Call auction benchmark", '-', 80);
    println!(
        "Concentrated levels: total={}ns per_run={}ns",
        concentrated_bench.total_ns, concentrated_bench.per_run_ns
    );
    println!(
        "Distributed levels : total={}ns per_run={}ns",
        distributed_bench.total_ns, distributed_bench.per_run_ns
    );
    println!("Saved benchmark to {}", output_path);

    Ok(())
}
