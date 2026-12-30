# can-budget

Offline CAN and ISO CAN FD frame timing, bus-load and bit-timing calculator.
Rust library and CLI. No dependencies, device access, telemetry or network I/O.

```text
  frame format + DLC + rates     periodic message list
               |                           |
               v                           v
        +-------------+              +------------+
        | frame cost  |------------->| bus budget |
        +-------------+              +------------+
          ns, bits, DLC              ppm, cycle load

  clock + bitrate + sample point --> timing candidates
```

## Quick start

Rust 1.88 or newer:

```sh
git clone https://github.com/roscore/can-budget.git
cd can-budget
cargo test --locked --offline
cargo run --locked --offline -- frame fd11 64 1000000 5000000 worst exact
cargo run --locked --offline -- plan examples/synthetic.csv 1000000 5000000 800000 worst exact
cargo run --locked --offline -- timing nominal 80000000 1000000 800000 0 3
```

The 64-byte FD frame costs 169.6 us with the conservative dynamic stuffing
bound at 1/5 Mbit/s. The synthetic plan uses 46.665% of the bus.

`classic11`, `classic29`, `fd11`, `fd29`; `exact` rejects invalid DLC
lengths, `pad` explicitly rounds FD lengths up. `worst` is a dynamic-stuff
upper bound; `none` removes dynamic stuffing but keeps ISO FD fixed stuff
bits. Set data rate equal to nominal for no rate switch.

CSV header: `name,format,payload,count,hz`. Counts and frequencies are
positive integers; names are unquoted (no commas). Loads use ppm: 1% = 10,000 ppm.

## Model

One successful data frame plus 3-bit intermission. Classic CAN counts
SOF through CRC, then delimiter/ACK/EOF. ISO FD includes stuff count, CRC17 or
CRC21 and fixed stuff bits. Both mixed BRS/CRC-delimiter bits are assigned
to the slower nominal rate. Dynamic-stuff bound: floor((raw_bits - 1) / 4),
assigning the maximum possible pre-switch share to nominal.

Frame times are rounded up to integer nanoseconds; load uses checked integer
arithmetic. The fastest-cycle view groups rows at the highest frequency.
Its own-group fit is a necessary condition, not a deadline or latency proof.

Bit timing searches generic nominal/data limits, picks the nearest sample
point per prescaler/TQ pair, and reports maximum possible SJW. It does not
program a controller; use the actual datasheet and oscillator constraints.

## Limits

No arbitration response-time analysis, retransmissions, errors, oscillator
or propagation delays, queue behavior, or physical measurements. Mixed
Classic and FD rows assume FD-compatible nodes, not legacy Classic-only
controllers on an FD bus. Planning estimates are not acceptance criteria.

Sources: [CiA Classical CAN](https://www.can-cia.org/can-knowledge/can-cc),
[CiA CAN FD](https://can-cia.org/can-knowledge/can-fd-the-basic-idea),
[CiA CRC in CAN frames](https://www.can-cia.org/can-knowledge/cyclic-redundancy-check-crc-in-can-frames).
Design inspiration: [can-load](https://github.com/roscore/can-load/tree/d9a6d4d26dbe4e684bfdbcbf901050cdfcf3e976).
MIT license.
