_cache = {}


def remember(key, value):
    _cache[key] = value
    return value


def recall(key):
    return _cache.get(key)
