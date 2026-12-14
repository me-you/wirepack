#!/bin/sh
# Downloads the real-world data (the JSON files of the simdjson benchmarks) into data/real/.
# The files come from https://github.com/simdjson/simdjson-data and https://github.com/simdjson/simdjson
# under their own licenses, so they are not part of this repository.
set -e
cd "$(dirname "$0")"
mkdir -p real
tmp=$(mktemp -d)
git clone -q --depth 1 --filter=blob:none --no-checkout https://github.com/simdjson/simdjson-data "$tmp/d"
(cd "$tmp/d" && git -c gc.auto=0 checkout HEAD -- $(for f in apache_builds canada github_events gsoc-2018 instruments mesh update-center random semanticscholar-corpus google_maps_api_response twitter_timeline marine_ik; do echo jsonexamples/$f.json; done))
cp "$tmp"/d/jsonexamples/*.json real/
git clone -q --depth 1 --filter=blob:none --sparse https://github.com/simdjson/simdjson "$tmp/s"
(cd "$tmp/s" && git sparse-checkout set jsonexamples)
cp "$tmp"/s/jsonexamples/twitter.json "$tmp"/s/jsonexamples/citm_catalog.json "$tmp"/s/jsonexamples/amazon_cellphones.ndjson real/
rm -rf "$tmp"
ls -l real
