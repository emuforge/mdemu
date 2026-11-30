#!/usr/bin/env bash
# Assembles the Mega CD's boot code to mega_cd/boot/boot.bin, and the programs that test it to
# test.bin and more.bin. It needs binutils for the 68000 (binutils-m68k-linux-gnu in Debian). Building mdemu
# does not.
set -euo pipefail
cd "$(dirname "$0")/../crates/mdemu-core/src/mega_cd/boot"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for part in sub main test more; do
    m68k-linux-gnu-as -m68000 -I "$work" -o "$work/$part.o" "$part.s"
    m68k-linux-gnu-ld -Ttext=0 --oformat=binary -e 0 -o "$work/$part.bin" "$work/$part.o"
done
cp "$work/main.bin" boot.bin
cp "$work/test.bin" test.bin
cp "$work/more.bin" more.bin
chmod 644 boot.bin test.bin more.bin
