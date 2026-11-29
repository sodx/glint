import collections


class AuditError(Exception):
    pass


def audit(order_lines, reserved):
    want = collections.Counter()
    for oid, sku, qty in order_lines:
        want[(oid, sku)] += qty
    got = collections.Counter()
    for oid, sku, qty in reserved:
        got[(oid, sku)] += qty
    problems = [f"{oid} {sku}: ordered {want[(oid, sku)]}, reserved {got[(oid, sku)]}"
                for oid, sku in sorted(set(want) | set(got)) if want[(oid, sku)] != got[(oid, sku)]]
    if problems:
        raise AuditError(f"audit: {len(problems)} problem{'s' if len(problems) > 1 else ''}")
    return "audit: ok"
