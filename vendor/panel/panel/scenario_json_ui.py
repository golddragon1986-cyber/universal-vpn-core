"""Shared JSON tab for scenario editors."""
import html
import json
from pathlib import Path

from ui_i18n import text


def parse_document(raw):
    def pairs(items):
        result = dict(items)
        if len(result) != len(items):
            raise ValueError("JSON содержит повторяющиеся ключи.")
        return result

    def invalid_number(_):
        raise ValueError("Укажите допустимое число в JSON.")

    try:
        document = json.loads(raw, object_pairs_hook=pairs, parse_constant=invalid_number)
        # Exponents that overflow a finite float do not reach parse_constant.
        json.dumps(document, allow_nan=False).encode("utf-8")
    except (json.JSONDecodeError, UnicodeError, RecursionError) as error:
        raise ValueError("Проверьте синтаксис JSON.") from error
    except ValueError as error:
        if str(error).startswith("Out of range"):
            raise ValueError("Укажите допустимое число в JSON.") from error
        raise
    if not isinstance(document, dict):
        raise ValueError("Конфигурация сценария должна быть объектом JSON.")
    return document


def render_tabs(key, fields_html, document, *, action, inputs, read_only=False):
    key = html.escape(str(key), quote=True)
    label = html.escape(text("Параметры"))
    name = f"scenario-{key}"
    encoded = html.escape(json.dumps(document, ensure_ascii=False, indent=2))
    readonly = ' readonly' if read_only else ''
    values = {"action": action, **inputs}
    hidden = ''.join(f'<input type="hidden" name="{html.escape(field, quote=True)}" '
                     f'value="{html.escape(str(value), quote=True)}">' for field, value in values.items())
    buttons = '' if read_only else (
        f'<div class="scenario-json-actions"><button type="submit">{html.escape(text("Сохранить в черновик"))}</button>'
        '<span data-scenario-json-status role="status"></span></div>')
    return f"""
<style>
.scenario-json-tabs {{display:flex;gap:6px;margin:0 0 12px}}
.scenario-json-tabs [aria-selected="true"] {{border-color:var(--ui-accent,#6085fa)}}
body .unified-main .scenario-json-editor textarea {{box-sizing:border-box;width:100%;min-height:0;height:calc(200dvh / 3);
  font:13px/1.5 ui-monospace,monospace;white-space:pre;overflow:auto}}
.scenario-json-actions {{display:flex;align-items:center;flex-wrap:wrap;gap:10px;margin-top:8px}}
</style>
<div data-scenario-json-editor>
  <div class="scenario-json-tabs" role="tablist" aria-label="{label}">
    <button id="{name}-fields-tab" type="button" role="tab" data-scenario-tab="fields"
            aria-selected="true" aria-controls="{name}-fields">{label}</button>
    <button id="{name}-json-tab" type="button" role="tab" data-scenario-tab="json"
            aria-selected="false" aria-controls="{name}-json" tabindex="-1">JSON</button>
  </div>
  <div id="{name}-fields" role="tabpanel" aria-labelledby="{name}-fields-tab">{fields_html}</div>
  <div id="{name}-json" role="tabpanel" aria-labelledby="{name}-json-tab" hidden>
    <form class="scenario-json-editor" method="post" action="/api/configuration/stage">
      {hidden}<textarea name="scenario_json" aria-label="JSON" spellcheck="false"{readonly}>{encoded}</textarea>
      {buttons}
    </form>
  </div>
</div>
<script>{Path(__file__).with_suffix('.js').read_text(encoding="utf-8")}</script>
"""
