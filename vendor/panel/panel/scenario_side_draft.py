"""Store provider scenario patches in the common configuration draft."""
from configuration_draft import VIEW, staging


def get(kind, key):
    view = VIEW.get() or {}
    return view.get('scenario_changes', {}).get(kind, {}).get(key)


def put(kind, key, entry):
    if not staging():
        raise ValueError('Откройте общий черновик конфигурации.')
    view = VIEW.get()
    changes = view.setdefault('scenario_changes', {})
    entries = changes.setdefault(kind, {})
    if entry is not None:
        entries[key] = entry
    else:
        entries.pop(key, None)
        if not entries:
            changes.pop(kind)
        if not changes:
            view.pop('scenario_changes')
