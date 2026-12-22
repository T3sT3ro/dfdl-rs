#!/usr/bin/env bash
# Replaces conformance/daffodil/resources with the test resources of a Daffodil release, and
# writes conformance/daffodil/ignored.txt, the test cases that Daffodil's build does not run.
# Usage: scripts/fetch-daffodil-tests.sh v4.3.1
set -euo pipefail
tag="${1:?usage: $0 <daffodil-tag>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
dest="$root/conformance/daffodil"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

git clone --quiet --depth 1 --branch "$tag" --filter=blob:none --sparse \
  https://github.com/apache/daffodil.git "$tmp/daffodil"
git -C "$tmp/daffodil" sparse-checkout set \
  daffodil-test/src/test/resources daffodil-test/src/test/scala \
  daffodil-core/src/main/resources/org/apache/daffodil/xsd daffodil-core/src/main/resources/IBMdefined

rm -rf "$dest/resources"
mkdir -p "$dest/resources/org/apache/daffodil/xsd"
cp -r "$tmp/daffodil/daffodil-test/src/test/resources/." "$dest/resources/"
cp "$tmp/daffodil/daffodil-core/src/main/resources/org/apache/daffodil/xsd/"* "$dest/resources/org/apache/daffodil/xsd/"
cp -r "$tmp/daffodil/daffodil-core/src/main/resources/IBMdefined" "$dest/resources/"
cp "$tmp/daffodil/LICENSE" "$tmp/daffodil/NOTICE" "$dest/"
python3 "$root/scripts/daffodil-ignored-tests.py" "$tmp/daffodil/daffodil-test/src/test/scala" "$dest/resources" "$tag" \
  > "$dest/ignored.txt"
echo "Fetched Daffodil $tag ($(git -C "$tmp/daffodil" rev-parse --short HEAD)). Update the version in $dest/README.md."
