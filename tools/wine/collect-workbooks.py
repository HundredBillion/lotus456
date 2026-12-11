"""Collect workbook probes into one test file.

Usage: collect-workbooks.py DIR OUT
DIR holds, per probe, NAME.decl and NAME.lss (run by script-probe.sh; the
probe saves the workbook with CurrentDocument.SaveAs), NAME.out (what it
printed) and NAME.cells (`l456 cells` of the workbook 1-2-3 saved).
"""
import os, sys
d, out = sys.argv[1], sys.argv[2]
names = sorted(f[:-6] for f in os.listdir(d) if f.endswith('.cells'))
def rd(n, ext):
    p = os.path.join(d, n + ext)
    return open(p).read().replace('\r\n', '\n').rstrip('\n') if os.path.exists(p) else ''
with open(out, 'w') as o:
    for n in names:
        o.write(f'#### {n}\n{rd(n, ".decl")}\n==== probe\n{rd(n, ".lss")}\n==== out\n{rd(n, ".out")}\n==== cells\n{rd(n, ".cells")}\n')
print(len(names), 'workbook probes')
