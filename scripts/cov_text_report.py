#!/usr/bin/env python3
"""cov_text_report.py cov.text.gz [--files REGEX] [--detail] : per-file line / branch coverage of the scope from `llvm-cov report --text`."""
import gzip, re, sys, collections

SCOPE = re.compile(r'src/cmd/(erasure_object/|erasure_sets/|event_notification|global_heal/|handler_api/|http_stats/|erasure_server_pool)')

def parse(path):
    opener = gzip.open if path.endswith('.gz') else open
    files = collections.OrderedDict()
    cur = None
    line_re = re.compile(r'^\s*(\d+)\|\s*([0-9.]+[kMGT]?)\|(.*)$')
    br_re = re.compile(r'^\s*\|\s*Branch \((\d+):(\d+)\): \[(?:True: ([0-9.]+[kMGT]?)|Folded - Ignored)(?:, False: ([0-9.]+[kMGT]?))?\]')
    last_line = 0
    with opener(path, 'rt', encoding='utf8', errors='replace') as stream:
        for raw in stream:
            raw = raw.rstrip('\n')
            if raw.endswith(':') and raw.startswith('/'):
                cur = files.setdefault(raw[:-1], {'lines': {}, 'branches': {}, 'src': {}})
                continue
            if cur is None:
                continue
            match = line_re.match(raw)
            if match:
                number, count, text = int(match.group(1)), match.group(2), match.group(3)
                last_line = number
                cur['src'][number] = text
                if text.strip():
                    previous = cur['lines'].get(number)
                    zero = (count == '0')
                    cur['lines'][number] = zero if previous is None else (previous and zero)
                continue
            branch = br_re.match(raw)
            if branch:
                line, col = int(branch.group(1)), int(branch.group(2))
                true_count, false_count = branch.group(3), branch.group(4)
                key = (line, col)
                state = cur['branches'].setdefault(key, [True, True])  # [true side uncovered, false side uncovered]
                if true_count is not None and true_count != '0':
                    state[0] = False
                if false_count is not None and false_count != '0':
                    state[1] = False
                if true_count is None and false_count is None:
                    state[0] = state[1] = False
    return files

def main():
    path = sys.argv[1]
    pattern = re.compile(sys.argv[sys.argv.index('--files') + 1]) if '--files' in sys.argv else SCOPE
    detail = '--detail' in sys.argv
    files = parse(path)
    total = collections.Counter()
    for name, data in files.items():
        if not pattern.search(name):
            continue
        lines_total = len(data['lines'])
        lines_unc = sum(1 for value in data['lines'].values() if value)
        branches_total = len(data['branches']) * 2
        branches_unc = sum(int(a) + int(b) for a, b in data['branches'].values())
        short = name.split('/src/')[-1] if '/src/' in name else name
        total['lines'] += lines_total; total['lu'] += lines_unc; total['b'] += branches_total; total['bu'] += branches_unc
        print(f'{short}: lines {lines_total - lines_unc}/{lines_total} branches {branches_total - branches_unc}/{branches_total}')
        if detail and (lines_unc or branches_unc):
            for number in sorted(data['lines']):
                if data['lines'][number]:
                    print(f'  L{number}: {data["src"][number].strip()[:150]}')
            for (line, col), (t, f) in sorted(data['branches'].items()):
                if t or f:
                    side = 'true' if t and not f else 'false' if f and not t else 'both'
                    print(f'  B{line}:{col} {side}: {data["src"].get(line, "").strip()[:120]}')
    print(f'TOTAL lines {total["lines"] - total["lu"]}/{total["lines"]} branches {total["b"] - total["bu"]}/{total["b"]}')

main()
