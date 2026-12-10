"""Reapply edits to a subscription connection when its provider updates."""
from copy import deepcopy


_MISSING = object()


def _equal(left, right):
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(_equal(left[key], right[key]) for key in left)
    if isinstance(left, list):
        return len(left) == len(right) and all(_equal(x, y) for x, y in zip(left, right))
    return left == right


def _pointer(path, key):
    return path + '/' + key.replace('~', '~0').replace('/', '~1')


def _at(profile, path):
    for key in path.split('/')[1:]:
        if not isinstance(profile, dict):
            return _MISSING
        profile = profile.get(key.replace('~1', '/').replace('~0', '~'), _MISSING)
    return profile


def remaining_conflicts(paths, provider, effective):
    """Keep JSON pointers whose provider and effective values still disagree."""
    return [path for path in dict.fromkeys(path for path in paths
                                          if isinstance(path, str) and path.startswith('/'))
            if not _equal(_at(provider, path), _at(effective, path))]


def _merge(base, local, incoming, path, conflicts):
    if _equal(local, base):
        return incoming
    if _equal(incoming, base) or _equal(local, incoming):
        return local
    if isinstance(local, dict) and isinstance(incoming, dict) and (isinstance(base, dict) or base is _MISSING):
        previous = {} if base is _MISSING else base
        result = {}
        for key in dict.fromkeys((*incoming, *local, *previous)):
            value = _merge(previous.get(key, _MISSING), local.get(key, _MISSING),
                           incoming.get(key, _MISSING), _pointer(path, key), conflicts)
            if value is not _MISSING:
                result[key] = value
        return result
    conflicts.append(path)
    return local


def merge_overrides(provider, effective, incoming, paths=()):
    """Use provider changes and keep local values on conflicting fields."""
    conflicts = []
    if (provider.get('type') != incoming.get('type') or provider.get('type') != effective.get('type')):
        # A protocol change affects the schema of the entire object.
        if _equal(effective, provider):
            merged = incoming
        else:
            merged = effective
            if not _equal(provider, incoming) and not _equal(effective, incoming):
                conflicts.append('/type')
    else:
        merged = _merge(provider, effective, incoming, '', conflicts)
    return deepcopy(merged), remaining_conflicts([*paths, *conflicts], incoming, merged)


def same_connection(left, right):
    """Compare JSON values without treating a boolean as a number."""
    return _equal(left, right)
