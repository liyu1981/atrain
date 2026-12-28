#!/bin/bash

set -x
cargo build --release
cp ./target/release/atrain ~/.local/bin/
