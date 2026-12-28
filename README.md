# nano7-ldac (WIP)

A Rust Bluetooth audio receiver experiment targeting the seventh-generation iPod nano. This public snapshot contains the host-testable audio pipeline, not an installer or a working device release.

- `n7-a2dp`: codec capability negotiation and RTP packet parsing.
- `n7-codec`: LDAC, SBC and aptX decoder adapters.
- `n7-transport`: the receive path from A2DP media packets to decoded PCM.

The decoders come from a pinned [Symphonia fork](https://github.com/M0Rf30/Symphonia) under MPL-2.0. No decoder code is vendored here.

Run the host unit tests with Rust 1.99 or newer:

```sh
cargo test --locked --workspace
```

This snapshot does not test the physical iPod and does not include device bring-up, firmware, or recorded-audio fixtures. The private development repository is not synchronized to this snapshot.
