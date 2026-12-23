# Every place that allocates, one to a line: bytes and blocks over the run's
# 20 requests, then its frames from the innermost out. Names and counts only.
.ftbl as $f
| .pps[]
| "PP\t\(.tb)\t\(.tbk)\t" + ([.fs[] | $f[.] | sub("^0x[0-9a-f]+: "; "") | .[0:170]] | .[0:45] | join("\t"))
