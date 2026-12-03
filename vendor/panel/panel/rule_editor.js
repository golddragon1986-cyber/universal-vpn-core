(() => {
    const dialog = document.getElementById("rule-geo-picker");
    const open = document.getElementById("rule-geo-open");
    const fields = document.getElementById("rule-geo-fields");
    const summary = document.getElementById("rule-geo-summary");
    const choices = [...dialog.querySelectorAll('input[type="checkbox"]')];

    open.addEventListener("click", () => {
        const selected = new Set([...fields.children].map(input => input.value));
        for (const choice of choices) choice.checked = selected.has(choice.value);
        dialog.showModal();
    });
    document.getElementById("rule-geo-cancel").addEventListener("click", () => dialog.close());
    document.getElementById("rule-geo-confirm").addEventListener("click", () => {
        const selected = choices.filter(choice => choice.checked);
        fields.replaceChildren();
        summary.replaceChildren();
        for (const choice of selected) {
            const input = document.createElement("input");
            input.type = "hidden";
            input.name = "geo_file";
            input.value = choice.value;
            fields.append(input);
            const label = document.createElement("span");
            label.textContent = choice.dataset.label;
            summary.append(label);
        }
        if (!selected.length) summary.textContent = summary.dataset.empty;
        dialog.close();
    });
})();
