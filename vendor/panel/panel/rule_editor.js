(() => {
    const editor = document.getElementById("service-editor");
    const form = document.getElementById("rule-editor-form");
    const dialog = document.getElementById("rule-geo-picker");
    const open = document.getElementById("rule-geo-open");
    const choices = [...dialog.querySelectorAll('input[type="checkbox"]')];

    function bindAttachments(prefix, inputName) {
        const fields = document.getElementById(prefix + "-fields");
        const summary = document.getElementById(prefix + "-summary");
        const opener = document.getElementById(prefix + "-open");
        const initial = new Map([...fields.children].map(input => [input.value, input.dataset.label]));
        let selected = new Map(initial);

        function render() {
            fields.replaceChildren();
            summary.replaceChildren();
            for (const [value, text] of selected) {
                const input = document.createElement("input");
                input.type = "hidden";
                input.name = inputName;
                input.value = value;
                fields.append(input);

                const chip = document.createElement("span");
                chip.className = "rule-geo-chip";
                const label = document.createElement("span");
                label.textContent = text;
                const remove = document.createElement("button");
                remove.type = "button";
                remove.className = "rule-geo-remove";
                remove.dataset.geoValue = value;
                remove.textContent = "×";
                remove.setAttribute("aria-label", summary.dataset.remove + " " + text);
                chip.append(label, remove);
                summary.append(chip);
            }
            if (!selected.size) summary.textContent = summary.dataset.empty;
        }

        summary.addEventListener("click", event => {
            const remove = event.target.closest("button[data-geo-value]");
            if (!remove || form.dataset.saving === "1") return;
            const index = [...selected.keys()].indexOf(remove.dataset.geoValue);
            selected.delete(remove.dataset.geoValue);
            render();
            const buttons = summary.querySelectorAll("button");
            (buttons[Math.min(index, buttons.length - 1)] || opener).focus();
        });
        render();
        return {
            current: () => selected,
            set(value) { selected = value; render(); },
            reset() { selected = new Map(initial); render(); },
        };
    }

    const files = bindAttachments("rule-geo", "geo_file");
    const categories = bindAttachments("rule-index", "geo_category_ref");
    bindRuleCategorySearch(categories, form);

    open.addEventListener("click", () => {
        if (form.dataset.saving === "1") return;
        for (const choice of choices) choice.checked = files.current().has(choice.value);
        dialog.showModal();
    });
    document.getElementById("rule-geo-cancel").addEventListener("click", () => dialog.close());
    document.getElementById("rule-geo-confirm").addEventListener("click", () => {
        files.set(new Map(choices.filter(choice => choice.checked)
            .map(choice => [choice.value, choice.dataset.label])));
        dialog.close();
    });

    document.addEventListener("DOMContentLoaded", () => {
        document.getElementById("rule-editor-open").addEventListener("click", () => editor.showModal());
    });
    document.getElementById("rule-editor-cancel").addEventListener("click", () => {
        if (form.dataset.saving !== "1") editor.close();
    });
    editor.addEventListener("cancel", event => {
        if (form.dataset.saving === "1") event.preventDefault();
    });
    editor.addEventListener("close", () => {
        if (editor.hasAttribute("data-editing")) {
            location.replace(editor.dataset.returnUrl);
            return;
        }
        form.reset();
        form.querySelector("[data-import-status]")?.remove();
        files.reset();
        categories.reset();
    });
    if (editor.hasAttribute("data-editing")) editor.showModal();
})();
