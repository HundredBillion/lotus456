"""Collect script probes and 1-2-3's answers into one test file.

Usage: collect-probes.py DIR OUT
DIR holds NAME.lss (a probe body for script-probe.sh), NAME.decl (its
declarations, if any) and NAME.out (what 1-2-3 9.8 wrote). OUT gets, for
each:
    #### NAME
    [<declarations>
    ==== probe]
    <probe>
    ==== 1-2-3
    <output>
"""
import os, sys
d, out = sys.argv[1], sys.argv[2]
names = sorted(f[:-4] for f in os.listdir(d) if f.endswith('.lss') and os.path.exists(os.path.join(d, f[:-4] + '.out')))
with open(out, 'w') as o:
    for n in names:
        lss = open(os.path.join(d, n + '.lss')).read().replace('\r\n', '\n').rstrip('\n')
        res = open(os.path.join(d, n + '.out')).read().replace('\r\n', '\n').rstrip('\n')
        decl = os.path.join(d, n + '.decl')
        head = ''
        if os.path.exists(decl):
            head = open(decl).read().replace('\r\n', '\n').rstrip('\n') + '\n==== probe\n'
        o.write(f'#### {n}\n{head}{lss}\n==== 1-2-3\n{res}\n')
print(len(names), 'probes')
