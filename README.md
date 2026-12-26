# 🔥 Lighting Match Engine Core 🔥

**Built with Rust for Blazing-Fast Performance**

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust](https://img.shields.io/badge/rust-1.70.0-orange.svg)](https://www.rust-lang.org/)
[![Build Status](https://img.shields.io/travis/com/philipgreat/lighting-match-engine-core.svg)](https://travis-ci.com/philipgreat/lighting-match-engine-core)

The Lighting Match Engine Core is a minimal, lighting-fast matching engine designed for a single purpose: **matching orders with extreme speed and reliability**.

It's a focused, no-frills engine that you can build upon. Each instance serves a single product, making it highly efficient and scalable.

## 🚀 Why Choose Lighting Match Engine Core?

*   **⚡️ Blazing Fast:** Written in Rust, it's designed for performance. We're talking nanosecond-level precision.
*   **💪 Lean Runtime:** The current repo keeps dependencies minimal and focuses on in-memory matching logic, order-book structures, and benchmarking utilities.
*   **💡 Simple & Focused:** It does one thing and does it well: matching. No unnecessary features, no bloat.
*   **🌐 Universal:** Use it for a wide range of products:
    *   Stocks & Cryptocurrencies
    *   Futures & Options
    *   Forex & Commodities
    *   NFTs & Real Estate
    *   ...and much more!

## ✨ Key Features

*   **Two In-Memory Books:** Choose between `dense` and `sparse` order book implementations at startup.
*   **Continuous Matching:** Buy and sell orders are matched in memory with price/time priority behavior in the order book implementations.
*   **Call Auctions:** Opening and optional closing auction flows are implemented through `SessionRunner` and `CallAuctionPool`.
*   **Order Price Modes:** Shared order types support both market and limit price modes; call auction entry currently accepts limit orders only.
*   **Wire Codec:** Submit, cancel, trade, stats, and reject messages are encoded into fixed 64-byte packets.
*   **Built-In Benchmarks:** `match-timing` latency measurement and call-auction benchmark paths are included in the executable and stats modules.
*   **Configurable Runtime:** CLI flags control product ID, instance name, test book size, book type, tick, base price, max levels, and trade cap.
*   **CPU Affinity Support:** The runtime can pin the matching thread to a CPU core via the cross-platform `cpu_affinity` module.

## 📄 Project Summary

*   One-page PDF summary: [lighting-match-engine-core-summary.pdf](/Users/Philip/githome/lighting-match-engine-core/output/pdf/lighting-match-engine-core-summary.pdf)

## 🛠️ Quick Start

Get up and running in minutes!

1.  **Start the Engine:**

    ```bash
    make
    ```

    or

    ```bash
    cargo run --features match-timing --release -- --prodid 7 --name AAPL --test-order-book-size 50k
    ```

    This command starts a demo/benchmark run for product `7` with instance tag `AAPL` and seeds a test order book with `50k` bids and `50k` asks.

### Benchmark contract

The fixed opening demo runs on a separate book when its prices fit the grid.
The benchmark seeds N bids and N asks using the configured product, base and tick.
Each cycle adds a bid, sells into it, adds an ask and buys into it. Each side
finishes with its original depth. There are 500 warm-up cycles followed by
500 measured cycles (2,000 submissions, 1,000 trades). The timer excludes
setup and warm-up. These are synthetic in-process rates.

* Use `make notiming` for throughput without individual timing.
* Use `make` for instrumented throughput and request latency. Each line of
  the .perf file is elapsed nanoseconds around one submit, including non-fills.
  A clock may round short intervals to zero. Do not compare to old per-fill files.
* The auction benchmark times execute_auction_into, excluding pool setup,
  warm-up and template copying. It includes price discovery and book rebuild.
* Release uses the portable Cargo profile. Use `make native` for a host-only build.
* Trade capacity is an initial reservation. Reports can grow without truncation.

### Order lifecycle

One book serves one product. Active IDs must be unique. Cancellation removes
the order immediately, keeping FIFO for survivors. A canceled or fully filled
ID can be reused. Limit orders must lie on the base-relative grid. Dense has an
upper bound. Market orders ignore price, consume liquidity and never rest.
Quantities must be positive. Aggregate quantities use u64.

Opening requires an empty continuous book. Execution is required exactly once.
Opening leftovers transfer to continuous trading, preserving remaining quantity
and time priority, with arrival sequence breaking ties. Closing and interruption
leftovers are returned in `EngineState.auction_remainders` for the caller to drain.
Existing continuous orders do not participate in those separate pools.
Cancellation through EngineState is allowed during entry and continuous trading.

Frames remain 64 bytes. Trade byte 56 identifies mock involvement (1 for mock).
Status bytes 44..52 retain the two low volume words and 52..60 carry the high
words in bid/ask order (zero-based, end exclusive, big endian). Consumers must
read both parts for volumes exceeding u32. Error codes 1003 through 1007 denote
duplicate ID, product mismatch, zero quantity, resting market order and invalid phase.

## ⚙️ How It Works

The engine follows a simple, robust workflow:

1.  **Parse Config:** `config::get_config()` reads CLI flags and selected environment variables into `AppConfig`.
2.  **Build Order Book:** `orderbook::factory::build_order_book()` creates either a dense or sparse in-memory book.
3.  **Run Demo Session:** `system::run_demo_session()` drives opening auction, continuous trading, and optional closing auction transitions through `EngineState`.
4.  **Seed and Benchmark:** `main.rs` seeds a sample book, submits benchmark orders, measures match latency, and prints stats tables/results.
5.  **Serialize Messages:** `protocol::codec` can encode submit/cancel/trade/stats/error packets; live socket I/O is not implemented in this repo snapshot.

## 🧩 What's in the Box (and What's Not)

This engine is the core of a trading system. You'll need to build the surrounding systems to create a complete solution.

**In Scope:**

*   A simple, robust, and fast matching engine.

**Out of Scope:**

*   Product Management System
*   Market Data System
*   Order Management System (OMS)
*   Risk Management System
*   ...and other external systems.

## 📚 Architecture Docs

The current matching-core boundaries, market terms, and session concepts are documented here:

*   [Market Terms And Configuration](/Users/Philip/githome/lighting-match-engine-core/docs/market-terms-and-configuration.md)
*   [Case Handling Guide](/Users/Philip/githome/lighting-match-engine-core/docs/case-handling-guide.md)

## 🤝 Contributing

We welcome contributions from the community! Whether you want to fix a bug, add a feature, or improve the documentation, we'd love to have your help.

## 📜 License

This project is licensed under the [MIT License](./LICENSE.md).

## 💬 Contact

Have questions or want to get involved?

*   **Telegram:** <https://t.me/philip_is_online>
