(() => {
    const deletion = document.getElementById("scenario-delete-dialog");
    if (deletion) {
        const form = deletion.querySelector("form");
        const action = form.elements.action;
        const target = form.elements.scenario;
        const confirmation = form.elements.confirm_scenario;
        const heading = deletion.querySelector("h2");
        const label = deletion.querySelector("#scenario-delete-name");
        const details = deletion.querySelector("#scenario-delete-details");
        const status = form.querySelector("[data-import-status]");
        const dismiss = () => {
            if (form.dataset.saving !== "1") deletion.close();
        };
        document.addEventListener("click", event => {
            const button = event.target.closest("[data-scenario-delete-open]");
            if (!button) return;
            const key = button.dataset.scenarioDeleteOpen;
            const failover = button.dataset.scenarioDeleteFailover;
            action.value = failover ? "scenario_failover_delete" : "scenario_delete";
            target.name = failover ? "task_id" : "scenario";
            confirmation.name = failover ? "confirm_task_id" : "confirm_scenario";
            target.value = confirmation.value = key;
            heading.textContent = failover ? heading.dataset.failoverTitle : heading.dataset.scenarioTitle;
            label.textContent = button.dataset.scenarioDeleteName;
            details.textContent = failover ? details.dataset[failover] : "";
            details.hidden = !failover;
            status.textContent = "";
            deletion.showModal();
        });
        deletion.querySelector("[data-scenario-delete-cancel]").addEventListener("click", dismiss);
        deletion.addEventListener("cancel", event => {
            if (form.dataset.saving === "1") event.preventDefault();
        });
        bindDialogBackdrop(deletion, dismiss);
    }

    if (document.querySelector(".scenario-embedded")) {
        const notify = detail => window.parent.postMessage(detail, location.origin);
        const close = document.querySelector("[data-scenario-dismiss]");
        const dismiss = () => {
            if (window.parent === window) location.replace(close?.getAttribute("href") || "/?tab=scenarios");
            else notify({type: "scenario-editor-close"});
        };
        close?.addEventListener("click", event => {
            event.preventDefault();
            dismiss();
        });
        document.addEventListener("keydown", event => {
            if (event.key !== "Escape" || event.defaultPrevented || document.querySelector("dialog[open]")) return;
            event.preventDefault();
            dismiss();
        });
        document.addEventListener("configuration-draft-changed", event => {
            notify({type: "scenario-editor-saved", ...event.detail});
        });
        const url = new URL(location.href);
        const serviceId = url.searchParams.get("service_id");
        if (serviceId) {
            const link = [...document.querySelectorAll("#scenario-rule-results a[href$='#service-editor']")]
                .find(item => new URL(item.href).searchParams.get("service_id") === serviceId);
            url.searchParams.delete("service_id");
            url.searchParams.delete("dns_group");
            history.replaceState(history.state, "", url);
            link?.click();
        }
        return;
    }

    const dialog = document.getElementById("scenario-editor");
    const frame = dialog.querySelector("iframe");
    let opener, saved = false;

    // The iframe follows its content, so only the host viewport is a stable height reference.
    function sizeJsonField() {
        if (!dialog.open) return;
        const field = frame.contentDocument?.querySelector(".scenario-json-editor textarea");
        if (field) field.style.height = (window.innerHeight * 2 / 3) + "px";
    }
    window.addEventListener("resize", sizeJsonField);

    function fitEditor(content) {
        dialog.toggleAttribute("data-json", !!content.querySelector('[data-scenario-tab="json"][aria-selected="true"]'));
        const height = Math.ceil(content.getBoundingClientRect().height);
        const borders = dialog.offsetHeight - dialog.clientHeight;
        dialog.style.setProperty("--scenario-editor-height", (height + borders) + "px");
    }

    const resize = new ResizeObserver(([entry]) => fitEditor(entry.target));
    frame.addEventListener("load", () => {
        resize.disconnect();
        const contents = frame.contentDocument;
        if (!dialog.open || !contents || contents.URL === "about:blank") return;
        const content = contents.querySelector(".scenario-embedded");
        if (content) {
            sizeJsonField();
            fitEditor(content);
            resize.observe(content);
        }
        dialog.removeAttribute("aria-busy");
    });

    function open(url, link) {
        const tab = url.searchParams.get("tab");
        const profile = tab === "vpn" && url.searchParams.has("profile_scenario");
        if (dialog.open || url.origin !== location.origin || url.pathname !== "/" ||
            (tab !== "scenarios" && !profile)) return;
        opener = link;
        url.searchParams.set("scenario_embed", "1");
        dialog.setAttribute("aria-busy", "true");
        dialog.showModal();
        frame.contentWindow.location.replace(url.href);
    }

    document.addEventListener("click", event => {
        const toggle = event.target.closest("button[data-scenario-pair-toggle]");
        if (toggle) {
            const rows = document.getElementById(toggle.getAttribute("aria-controls"));
            const expanded = toggle.getAttribute("aria-expanded") !== "true";
            rows.hidden = !expanded;
            toggle.setAttribute("aria-expanded", String(expanded));
            return;
        }
        const link = event.target.closest("a[data-scenario-editor]");
        if (!link || event.defaultPrevented || event.button !== 0 ||
            event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        open(new URL(link.href), link);
    }, true);

    const url = new URL(location.href);
    const direct = document.body.hasAttribute("data-open-scenario-editor");
    if (direct) {
        const link = [...document.querySelectorAll(".scenario-list a[data-scenario-editor]")]
            .find(item => new URL(item.href).searchParams.get("edit") === url.searchParams.get("edit"));
        open(new URL(url), link);
    }

    const outside = event => {
        const bounds = dialog.getBoundingClientRect();
        return event.target === dialog && (event.clientX < bounds.left || event.clientX >= bounds.right ||
            event.clientY < bounds.top || event.clientY >= bounds.bottom);
    };
    let pressedOutside = false;
    dialog.dataset.customBackdrop = "";
    dialog.addEventListener("pointerdown", event => { pressedOutside = outside(event); });
    dialog.addEventListener("click", event => {
        const dismiss = pressedOutside && outside(event);
        pressedOutside = false;
        if (!dismiss) return;
        const contents = frame.contentDocument;
        const deletion = contents?.querySelector("#scenario-delete-dialog[open]");
        if (deletion) {
            deletion.querySelector("[data-scenario-delete-cancel]").click();
            return;
        }
        const source = contents?.querySelector(".scenario-geodata-dialog[open]");
        if (source) {
            source.close();
            return;
        }
        const editor = contents?.querySelector("#provider-rule-dialog[open], .dns-group-editor[open]");
        if (editor) {
            editor.close();
            return;
        }
        const rule = contents?.querySelector("#service-editor[open]");
        if (!rule) dialog.close();
        else if (!contents.querySelector("dialog[open]:not(#service-editor)")) {
            rule.querySelector("#rule-editor-cancel").click();
        }
    });
    window.addEventListener("message", event => {
        if (!dialog.open || event.source !== frame.contentWindow || event.origin !== location.origin) return;
        const message = event.data;
        if (message?.type === "scenario-editor-close") dialog.close();
        if (message?.type === "scenario-editor-saved") {
            saved = true;
            if (message.status) window.configurationDraft.updateStatus(message.status);
            if (["scenario_clone", "scenario_delete", "scenario_failover_delete", "scenario_failover_save", "scenario_failover_json_save"].includes(message.action)) dialog.close();
        }
    });
    dialog.addEventListener("close", () => {
        resize.disconnect();
        dialog.style.removeProperty("--scenario-editor-height");
        frame.contentWindow.location.replace("about:blank");
        if (direct) {
            url.searchParams.delete("edit");
            url.searchParams.delete("service_id");
            history.replaceState(history.state, "", url);
        }
        opener?.focus({preventScroll: true});
        if (saved) {
            const tab = url.searchParams.get("tab");
            if (tab === "routes") window.refreshRouteResults().catch(() => window.reloadPanelView());
            else if (tab === "quick-setup") {
                const dnsStep = opener?.closest("#quick-dns");
                if (dnsStep) dnsStep.dispatchEvent(new Event("wizard-dns-open"));
                else window.reloadPanelView();
            }
            else if (["dns", "geodata", "scenarios", "services", "vpn"].includes(tab)) window.reloadPanelView();
        }
        saved = false;
    });
})();
