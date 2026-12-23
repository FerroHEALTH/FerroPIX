# The places that allocate most, per request: bytes and blocks, by the first
# frame that is no allocator, collection or std code, with the frames above it.
def clean: sub("^0x[0-9a-f]+: "; "") | gsub("/home/runner/[^ ]*/(?<c>[^/]+/src/)"; "\(.c)");
def plumbing: test("^(<?(alloc|core|std|dhat|hashbrown|backtrace)::|__r|<?&?mut |<T as|<I as|<F as|<alloc|<core|<std|\\[root\\]|<hashbrown)");
.ftbl as $f
| [.pps[] | {tb, tbk, frames: [.fs[] | $f[.] | clean]} | .own = [.frames[] | select(plumbing | not)]] as $root | $root
| (map(.tb) | add) as $bytes | (map(.tbk) | add) as $blocks
| "total per request: \($bytes / 20) bytes, \($blocks / 20) blocks",
  (["bytes", "tb"], ["blocks", "tbk"] | . as [$name, $key]
   | "", "== by \($name)",
     ($root | group_by(.own[0]) | map({at: .[0].own[0:7], tb: (map(.tb) | add), tbk: (map(.tbk) | add)})
      | sort_by(-.[$key]) | .[0:30][]
      | "\(.tb / 20 | floor) B  \(.tbk / 20) blocks\n    \(.at | join("\n    < "))"))
