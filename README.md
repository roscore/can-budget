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

## CANopen profile budgets

CiA 401 (generic I/O) and CiA 402 (drives) traffic can be budgeted on
CANopen CC (CiA 301) or CANopen FD (CiA 1301):

```sh
cargo run --locked --offline -- canopen cc examples/canopen-cc.csv 1000000 1000000 800000 worst
cargo run --locked --offline -- canopen fd examples/canopen-fd.csv 1000000 5000000 800000 worst
```

```text
  caller mapping widths + PDO/service interval
                    |
                    v
      +-----------------------------+
      | profile-aware frame budget  |
      | 401 I/O | 402 drive | common|
      +-----------------------------+
       TPDO/RPDO/heartbeat/SYNC load
```

CSV header: `name,profile,service,id_bits,mapping_bits,count,interval_us`.
Profiles `401`, `402`, `common`; services `tpdo`, `rpdo`, `heartbeat`, `sync`.
For a PDO, define field widths explicitly (e.g. `16+32`), an 11- or 29-bit
identifier width, the number of **transmitted frames** per release (not
subscribers), and a positive period in microseconds. FD mapping uses whole
bytes and rounds the wire DLC up; padding is reported. CC supports bit-width
packing and up to 8 bytes. Heartbeat uses width `8`; one shared SYNC row
uses width `0` or `8` (CC), or `8` (FD).

Optional final CSV column `brs`: `inherit` keeps the existing plan-wide
rate selection, `on` uses the specified data rate, and `off` assigns the
entire FD frame to the nominal rate. Equal nominal and data rates produce
identical timing for all three selections. Classical plans only accept
`inherit`; explicit `on` or `off` is an error. Legacy seven-column
files are unchanged. The Rust API retains `Traffic`, `parse_csv` and
`plan`; use `TrafficWithBrs`, `parse_csv_with_brs` and `plan_with_brs`
for mixed FD rates.

```sh
cargo run --locked --offline -- canopen fd examples/canopen-fd-mixed.csv 1000000 5000000 800000 worst
```

The mixed example has two switched PDOs and one unswitched heartbeat:
246.6 us total per 1 ms release (24.6600%), versus 212.2 us (21.2200%)
if all three frames switch. Both are content-agnostic timing bounds.

The two synthetic examples estimate 29.5400% (CC) and 18.6896% (FD). They
have different caller-selected mappings and rates, not a measured comparison.

This is traffic planning only: no default PDO map is inferred or device
profile validated. No object dictionary, EDS/DCF import, COB-ID reservation,
configuration, state machine, live transport, arbitration, event-driven burst
bound or conformance testing. Include all actual periodic frames explicitly;
SDO/USDO, NMT, EMCY and sporadic traffic are not automatically counted.
Use verified device mappings before engineering sign-off.

Profile/communication references: [CiA 401](https://www.can-cia.org/can-knowledge/cia-401-series-i/o-device-profile),
[CiA 402](https://www.can-cia.org/can-knowledge/cia-402-series-canopen-device-profile-for-drives-and-motion-control),
[CANopen CC/FD](https://www.can-cia.org/can-knowledge/canopen),
[CC PDO](https://www.can-cia.org/can-knowledge/pdo-protocol/),
[FD PDO](https://www.can-cia.org/can-knowledge/pdo-protocol-1),
[CC SYNC](https://www.can-cia.org/can-knowledge/special-function-protocols),
[FD SYNC](https://www.can-cia.org/can-knowledge/sync-protocol),
[heartbeat](https://www.can-cia.org/can-knowledge/error-control-protocols).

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
point per prescaler/TQ pair, and reports an SJW upper bound constrained by
TSEG1, TSEG2, and the configured limit. The phase-segment-1 duration can be
smaller than TSEG1 when propagation time is allocated; the actual feasible SJW
may therefore be smaller; see [ST CAN timing reference](https://www.st.com/resource/en/reference_manual/rm0002-str71xf-microcontroller-family-stmicroelectronics.pdf#page=166).
It does not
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
