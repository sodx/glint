MAX_LINE_BYTES = 64_000


def too_long(line):
    return len(line.encode()) > MAX_LINE_BYTES
