#!/bin/sh
# Makes the fixtures in this folder from the made-up files in /in. It runs in the Docker image
# built from the Dockerfile beside it. From src-tauri, in Git Bash with Docker running:
#
#   docker build -t psp-manager-fixtures fixtures
#   PSP_MANAGER_FIXTURE_INPUTS="$TEMP/fixture-inputs" cargo test fixture_inputs -- --ignored
#   MSYS_NO_PATHCONV=1 docker run --rm -v "$(cygpath -w "$TEMP/fixture-inputs"):/in:ro" \
#       -v "$(pwd -W)/fixtures:/out" psp-manager-fixtures sh /out/make.sh
#
# The made-up files are made by src/fixtures.rs; if they change, the test there gives the new
# sums to put in it. The BPS patches of the tests are written by the tests themselves
# (src/patch/bps.rs).
#
# Every patch is applied again by the tool that made it and the result compared, so a fixture
# that the real tool would not accept never gets into the tests.
set -eu

out=/out
rm -rf "$out/7z" "$out/patch"
mkdir -p "$out/7z" "$out/patch"

# ---- 7z archives ---------------------------------------------------------------------------

cd /in/7z/game
pack() {
    name=$1
    shift
    7zz a -bso0 -bsp0 "$@" "$out/7z/$name" "Lumen Drift (USA).iso" readme.txt cover.jpg
    7zz t -bso0 -bsp0 -pSECRET "$out/7z/$name"
}
# Solid (the files packed as one stream, as 7-Zip does unless told otherwise) and not, with
# both of the usual methods.
pack solid-lzma2.7z -m0=lzma2 -ms=on
pack solid-lzma.7z -m0=lzma -ms=on
pack each-lzma2.7z -m0=lzma2 -ms=off
pack each-lzma.7z -m0=lzma -ms=off
# The other methods 7-Zip offers for a 7z archive, and the filters it puts in front of them.
pack ppmd.7z -m0=ppmd -ms=on
pack bzip2.7z -m0=bzip2 -ms=on
pack bcj.7z -m0=bcj -m1=lzma2
pack bcj2.7z -m0=bcj2 -m1=lzma:d25 -m2=lzma:d19 -m3=lzma:d19 -mb0:1 -mb0s1:2 -mb0s2:3
pack delta.7z -m0=delta:4 -m1=lzma2
pack stored.7z -mx0
# With a password: on the files only, and on their names too.
pack password.7z -pSECRET
pack password-names.7z -pSECRET -mhe=on
# Folders, one of them empty, and an empty file.
cd /in/7z/tool
7zz a -bso0 -bsp0 "$out/7z/tool.7z" Tool

# ---- xdelta patches ------------------------------------------------------------------------

cd /in/patch
xdelta() {
    tool=$1
    name=$2
    shift 2
    "$tool" -e -f "$@" -s before.iso after.iso "$out/patch/$name"
    "$tool" -d -f -s before.iso "$out/patch/$name" /tmp/check.iso
    cmp /tmp/check.iso after.iso
}
# Not packed, and packed in each of the three ways xdelta3 has (-S).
xdelta xdelta3 plain.xdelta -S none
xdelta xdelta3 djw.xdelta -9 -S djw
xdelta xdelta3 fgk.xdelta -9 -S fgk
xdelta xdelta3 lzma.xdelta -9 -S lzma
# Many small windows: lzma carries on from one window to the next, and a window's lists can
# be too short to be packed at all.
xdelta xdelta3 djw-small-windows.xdelta -S djw -W 16384
xdelta xdelta3 lzma-small-windows.xdelta -S lzma -W 16384
# fgk carries on from window to window too, but xdelta3 has a fault there: of most patches it
# makes with fgk and more than one window, it cannot read the second window itself. Three
# large windows is a case it can read; small windows is one it cannot. The second is kept to
# show that this app refuses it too, and does not make a wrong image of it.
xdelta xdelta3 fgk-windows.xdelta -S fgk -W 524288
xdelta3 -e -f -S fgk -W 16384 -s before.iso after.iso "$out/patch/fgk-unreadable.xdelta"
if xdelta3 -d -f -s before.iso "$out/patch/fgk-unreadable.xdelta" /tmp/check.iso 2>/dev/null; then
    echo "xdelta3 reads fgk-unreadable.xdelta: the test that expects it to be refused is out of date"
    exit 1
fi
# xdelta3 sees only half a megabyte of the game at a time: each window copies from its own
# part of it.
xdelta xdelta3 small-source-window.xdelta -B 524288 -W 65536
# Without checksums and without the notes xdelta3 keeps of the files' names.
xdelta xdelta3 no-checksum.xdelta -S none -n -A
# As xdelta3 makes it when asked for nothing, by 3.0.11 and by 3.1.0, and the other two ways
# of packing by 3.1.0.
xdelta xdelta3 default.xdelta
xdelta xdelta3-3.1 3.1-default.xdelta
xdelta xdelta3-3.1 3.1-djw.xdelta -S djw
xdelta xdelta3-3.1 3.1-fgk.xdelta -S fgk

# ---- PPF patches ---------------------------------------------------------------------------

ppf() {
    name=$1
    shift
    makeppf3 c "$@" before.iso after-in-place.iso "$out/patch/$name" >/dev/null
    cp before.iso /tmp/check.iso
    applyppf3 a /tmp/check.iso "$out/patch/$name" >/dev/null
    cmp /tmp/check.iso after-in-place.iso
}
# With the piece of the game that a patch is checked by (MakePPF's own choice), with what each
# change replaces ("undo data") too, with neither, and with a text at its end.
ppf plain.ppf -d "Lumen Drift in English"
ppf undo.ppf -u -d "Lumen Drift in English"
ppf no-check.ppf -x -d "Lumen Drift in English"
ppf text.ppf -u -d "Lumen Drift in English" -f file_id.diz

# ---- what was made -------------------------------------------------------------------------

echo "Made with: $(7zz | sed -n 2p)"
echo "           $(xdelta3 -V 2>&1 | head -1)"
echo "           $(xdelta3-3.1 -V 2>&1 | head -1)"
for patch in "$out"/patch/*.xdelta; do
    printf '%-32s %7s bytes  ' "$(basename "$patch")" "$(stat -c %s "$patch")"
    xdelta3 printhdrs "$patch" | awk '
        /VCDIFF header indicator/ { head = $0; sub(/.*: +/, "", head) }
        /VCDIFF secondary compressor/ { how = $0; sub(/.*: +/, "", how) }
        /VCDIFF window number/ { windows++ }
        /VCDIFF adler32 checksum/ { sums++ }
        /VCDIFF copy window offset/ { if ($NF != 0) moved++ }
        END { printf "%s; packed with %s; %d windows, %d with a checksum, %d copying from further in\n", head, head ~ /SECONDARY/ ? how : "nothing", windows, sums, moved }'
done
ls -l "$out/7z" "$out/patch" | awk 'NF > 8 { print $5, $9 }'
