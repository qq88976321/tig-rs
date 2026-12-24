#!/bin/sh
# bench/compare.sh base.tsv new.tsv  -> per-scenario medians and new/base ratios
awk -F'\t' '
function med(a, n,   i, j, t) { for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (a[j] < a[i]) { t = a[i]; a[i] = a[j]; a[j] = t } return a[int((n + 1) / 2)] }
function val(s) { sub(/^[a-z_]*=/, "", s); return s + 0 }
{ f = (FILENAME == ARGV[1]) ? "b" : "n"; k = f SUBSEP $2; c[k]++; if (!($2 in seen)) { seen[$2] = 1; order[++ns] = $2 }
  w[k, c[k]] = val($3); u[k, c[k]] = val($4); r[k, c[k]] = val($7); if (val($8) != 0) bad[k] = 1 }
END {
  printf "%-14s | %8s %8s %6s | %8s %8s %6s | %8s %8s %6s\n", "scenario", "wall C", "wall Rs", "ratio", "cpu C", "cpu Rs", "ratio", "rss C", "rss Rs", "ratio"
  for (s = 1; s <= ns; s++) { name = order[s]; split("b n", fs, " ")
    for (x = 1; x <= 2; x++) { k = fs[x] SUBSEP name; n = c[k]
      for (i = 1; i <= n; i++) { A[i] = w[k, i]; B[i] = u[k, i]; C[i] = r[k, i] }
      W[x] = n ? med(A, n) : -1; U[x] = n ? med(B, n) : -1; R[x] = n ? med(C, n) : -1 }
    printf "%-14s | %8.3f %8.3f %6s | %8.2f %8.2f %6s | %8d %8d %6s%s\n", name, W[1], W[2], (W[1] > 0 ? sprintf("%.2f", W[2] / W[1]) : "-"), U[1], U[2], (U[1] > 0 ? sprintf("%.2f", U[2] / U[1]) : "-"), R[1], R[2], (R[1] > 0 ? sprintf("%.2f", R[2] / R[1]) : "-"), ((("b" SUBSEP name) in bad) || (("n" SUBSEP name) in bad) ? "  (nonzero exit!)" : "")
  }
}' "$1" "$2"
