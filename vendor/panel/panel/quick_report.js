(() => {
  const panel = document.getElementById("quick-apply");
  const summary = panel.querySelector("#quick-report-summary");
  const status = panel.querySelector("#quick-report-status");
  const apply = panel.querySelector("#quick-report-apply");
  const speed = panel.querySelector("#quick-report-speed");
  const refresh = panel.querySelector("#quick-report-refresh");
  const output = panel.querySelector("#quick-report-speed-output");
  const client = panel.querySelector("#quick-report-client");
  const clientStatus = panel.querySelector("#quick-report-client-status");
  let report, measuring = false, applying = false;
  const number = value => Number(value).toLocaleString(document.documentElement.lang);
  const scenarios = {all: "Всё через VPN", blocked: "Всё что заблокировано через VPN",
    "outside-ru": "Всё кроме России через VPN", custom: "Настроить"};

  async function request(path, body) {
    const response = await fetch(path, body ? {method: "POST", body} : {cache: "no-store"});
    const data = await response.json();
    if (!response.ok || data.ok === false) throw new Error(data.message || "Ошибка запроса");
    return data;
  }

  function field(label, value) {
    const term = document.createElement("dt"), description = document.createElement("dd");
    term.textContent = label;
    description.textContent = value;
    summary.append(term, description);
  }

  async function update() {
    if (refresh.disabled) return;
    refresh.disabled = apply.disabled = speed.disabled = true;
    status.textContent = "Собираем отчёт…";
    try {
      report = await request("/api/quick-setup/report");
      const {routes, dns} = report;
      summary.replaceChildren();
      field("Сценарий", scenarios[report.scenario] || report.scenario);
      field("Основной маршрут", report.main_route);
      field("Маршруты в черновике", number(routes.draft));
      field("Из них для RouterOS", number(routes.planned));
      field("Ожидают применения на RouterOS", number(routes.pending) + " · +" +
        number(routes.added) + " / ~" + number(routes.updated) + " / −" + number(routes.removed));
      if (dns.real_suffixes.length) field("Правила RealIP", dns.real_suffixes.join(", ") + " · остальное FakeIP");
      else field("Имена для FakeIP в наборах", dns.mode === "real-ip" ? "0 · используется RealIP" :
        "Оценка: " + number(dns.fake_entries) + (dns.patterns ? " · шаблонов: " + number(dns.patterns) : ""));
      const cache = dns.router_cache;
      field("Кеш DNS RouterOS, занято / лимит", cache["cache-used"] != null && cache["cache-size"] != null
        ? number(cache["cache-used"]) + " / " + number(cache["cache-size"]) + " КиБ" : "Нет данных");
      field("Устройство настройки", report.client);
      summary.hidden = false;
      status.textContent = routes.blocked ? "Применение заблокировано. Порог — 10 000 маршрутов или изменений RouterOS." :
        routes.warning ? "Больше 1 000 маршрутов или изменений. Применение может нагрузить CPU и память RouterOS." : "";
      apply.disabled = routes.blocked || applying || measuring;
      speed.disabled = measuring || applying;
    } catch (error) {
      report = null;
      summary.hidden = true;
      status.textContent = error.message;
    } finally {
      refresh.disabled = false;
    }
  }

  function addRow(values) {
    const row = output.querySelector("tbody").insertRow();
    for (const value of values) row.insertCell().textContent = value;
  }

  function speedResult(result, streams) {
    if (typeof result === "number") return number(result) + " Мбит/с";
    if (typeof result === "string") return result;
    const details = [];
    if (result.mbps != null) details.push(number(result.mbps) + " Мбит/с");
    else if (result.opened < streams) details.push(`Подключилось ${result.opened} из ${streams}`);
    else details.push(`Завершилось ${result.completed} из ${streams} потоков`);
    if (result.retries) details.push(`Повторов подключения — ${result.retries}`);
    details.push(...result.errors);
    return details.join(" · ");
  }

  speed.addEventListener("click", async () => {
    if (!report || measuring || applying) return;
    const paths = ["scenario", "DIRECT", ...report.channels];
    measuring = apply.disabled = speed.disabled = true;
    output.querySelector("tbody").replaceChildren();
    output.hidden = false;
    try {
      for (const route of paths) {
        const label = route === "scenario" ? "Сценарий" : route.replace(/^CHANNEL-/, "");
        status.textContent = "Замер: " + label;
        try {
          const result = await request("/api/quick-setup/speed", new URLSearchParams({route}));
          const values = result.results.flatMap(row => row.passes.map(value => speedResult(value, row.streams)));
          addRow([label, ...values]);
        } catch (error) { addRow([label, error.message, "—", "—", "—"]); }
      }
    } finally {
      measuring = false;
      await update();
    }
  });

  client.addEventListener("click", async () => {
    client.disabled = true;
    clientStatus.textContent = "Проверяем HTTPS с этого устройства…";
    try {
      const start = performance.now();
      const response = await fetch("https://speed.cloudflare.com/__down?bytes=1024", {
        cache: "no-store", signal: AbortSignal.timeout(10000)
      });
      if (!response.ok || (await response.arrayBuffer()).byteLength !== 1024)
        throw new Error("Некорректный ответ HTTPS");
      clientStatus.textContent = "HTTPS работает · " + Math.round(performance.now() - start) + " мс";
    } catch (error) { clientStatus.textContent = "Проверка HTTPS не прошла: " + error.message; }
    finally { client.disabled = false; }
  });

  apply.addEventListener("click", async () => {
    if (!report || report.routes.blocked || applying || measuring) return;
    applying = apply.disabled = speed.disabled = true;
    status.textContent = "Применяем конфигурацию…";
    try {
      const data = await request("/api/actions/queue", new URLSearchParams({
        action: "configuration_apply", revision: report.revision
      }));
      for (;;) {
        await new Promise(resolve => setTimeout(resolve, 1200));
        let history;
        try { history = await request("/api/actions/history?before=" + (data.job_id + 1)); }
        catch { status.textContent = "Ожидаем связь с панелью…"; continue; }
        const job = history.jobs.find(item => item.id === data.job_id);
        if (!job) throw new Error("Задание применения не найдено");
        if (job.message) status.textContent = job.message;
        if (job.status === "failed") throw new Error(job.message || "Не удалось применить конфигурацию");
        if (job.status === "done") {
          client.click();
          break;
        }
      }
    } catch (error) { status.textContent = error.message; }
    finally { applying = false; report = null; }
  });

  refresh.addEventListener("click", update);
  panel.addEventListener("wizard-report-open", update);
})();
