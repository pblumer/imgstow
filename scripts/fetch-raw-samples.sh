#!/usr/bin/env bash
# Downloads one real camera RAW file per format into a folder, for the tests
# that read IMGSTOW_RAW_SAMPLES (ADR 0076). Files that are already there and
# complete are kept.
#
# The files come from raw.pixls.us and are CC0; they are fetched from the
# codec-corpus of Imazen on GitHub at a fixed commit and checked by SHA-256.
# They are about 120 MB together and are not part of this repository.
#
# Usage: scripts/fetch-raw-samples.sh <folder>
set -euo pipefail

dir=${1:?usage: scripts/fetch-raw-samples.sh <folder>}
base=https://media.githubusercontent.com/media/imazen/codec-corpus/370c70db1afef36792b0234814801e5d9a0968b4/raw-conformance/valid

mkdir -p "$dir"
if command -v sha256sum > /dev/null; then sha256=(sha256sum); else sha256=(shasum -a 256); fi
matches() { [ "$("${sha256[@]}" < "$2" | cut -d ' ' -f 1)" = "$1" ]; }
while read -r expected path; do
  file="$dir/$(basename "$path")"
  if [ -f "$file" ] && matches "$expected" "$file"; then
    continue
  fi
  echo "fetching $path"
  curl --fail --silent --show-error --location --retry 3 --output "$file.part" "$base/$path"
  matches "$expected" "$file.part" || { echo "$path: wrong checksum" >&2; exit 1; }
  mv "$file.part" "$file"
done <<'FILES'
8cbb84e04d93b005fe082da9c954122a612b5281af00aa088d767850f343fd38 bayer/canon_350d.cr2
e91e77a4533ed7cce551d83330676ea5c47dd5e55fb38adda7819366afdbdfc2 bayer/iphone12pro.dng
44e88bc77b7a531b22647bcd07b9393c4568062e8f0906d3bbdecb42fbe29e03 bayer/nikon_d40.nef
eeaaa6f8c246021c90c0ee29f6624e05ee6175601c85f4699e642f63a66df57d bayer/sony_nex3.arw
90bbf397b592f9ce9799477df4affbdf0025578c07eac26f928696b0d40d5121 proprietary/canon_eosr_craw.cr3
f4b013e78204ebaadd740d93416080856b3c51ec154760e2e2de0e552873044a proprietary/olympus_c5050z.orf
a245e9df9bb52553d9d362cddf7a7e9824f2c9751735b27bef623a347037662b proprietary/panasonic_gf1.rw2
e994a1fd6e87e392432fe146a35b0b88584dc2bd50bee2c8c7e886ac2b59fcde xtrans/fuji_xt1.raf
FILES
