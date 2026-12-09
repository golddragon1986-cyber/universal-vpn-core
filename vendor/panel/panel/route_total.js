document.addEventListener("DOMContentLoaded", () => {
    const results = document.getElementById("route-results");

    async function refreshTotal() {
        const counter = document.querySelector('[data-container-route-total=""]');
        if (!counter) return;
        counter.dataset.containerRouteTotal = "loading";
        const filters = results?.querySelector(".routes-search");
        const params = new URLSearchParams();
        if (filters) {
            params.set("q", filters.elements.q.value);
            params.set("rule", filters.elements.rule.value);
        }
        try {
            const response = await fetch("/api/container-route-total?" + params, {cache: "no-store"});
            if (!response.ok) return;
            const {total, cached} = await response.json();
            if (total === null || !counter.isConnected) return;
            counter.textContent = new Intl.NumberFormat(document.documentElement.lang).format(total);
            counter.dataset.containerRouteTotal = String(total);
            if (filters && cached) await window.refreshRouteResults();
        } catch {
            // The currently loaded page stays available if the total cannot be read.
        }
    }

    if (results) new MutationObserver(refreshTotal).observe(results, {childList: true});
    refreshTotal();
});
