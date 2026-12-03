(() => {
    const editor = document.getElementById("service-editor");
    const form = document.getElementById("rule-editor-form");
    const dialog = document.getElementById("rule-geo-picker");
    const open = document.getElementById("rule-geo-open");
    const fields = document.getElementById("rule-geo-fields");
    const summary = document.getElementById("rule-geo-summary");
    const choices = [...dialog.querySelectorAll('input[type="checkbox"]')];
    const labels = new Map(choices.map(choice => [choice.value, choice.dataset.label]));
    const initial = new Set([...fields.children].map(input => input.value));
    let selected = new Set(initial);

    function renderFiles() {
        fields.replaceChildren();
        summary.replaceChildren();
        for (const id of selected) {
            const input = document.createElement("input");
            input.type = "hidden";
            input.name = "geo_file";
            input.value = id;
            fields.append(input);

            const chip = document.createElement("span");
            chip.className = "rule-geo-chip";
            const label = document.createElement("span");
            label.textContent = labels.get(id);
            const remove = document.createElement("button");
            remove.type = "button";
            remove.className = "rule-geo-remove";
            remove.dataset.geoFile = id;
            remove.textContent = "×";
            remove.setAttribute("aria-label", summary.dataset.remove + " " + label.textContent);
            chip.append(label, remove);
            summary.append(chip);
        }
        if (!selected.size) summary.textContent = summary.dataset.empty;
    }

    summary.addEventListener("click", event => {
        const remove = event.target.closest("button[data-geo-file]");
        if (!remove || form.dataset.saving === "1") return;
        const remaining = [...selected];
        const index = remaining.indexOf(remove.dataset.geoFile);
        selected.delete(remove.dataset.geoFile);
        renderFiles();
        const buttons = summary.querySelectorAll("button");
        (buttons[Math.min(index, buttons.length - 1)] || open).focus();
    });
    open.addEventListener("click", () => {
        if (form.dataset.saving === "1") return;
        for (const choice of choices) choice.checked = selected.has(choice.value);
        dialog.showModal();
    });
    document.getElementById("rule-geo-cancel").addEventListener("click", () => dialog.close());
    document.getElementById("rule-geo-confirm").addEventListener("click", () => {
        selected = new Set(choices.filter(choice => choice.checked).map(choice => choice.value));
        renderFiles();
        dialog.close();
    });

    const launch = document.getElementById("rule-editor-open");
    launch.addEventListener("click", () => editor.showModal());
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
        selected = new Set(initial);
        renderFiles();
    });
    renderFiles();
    if (editor.hasAttribute("data-editing")) editor.showModal();
})();
