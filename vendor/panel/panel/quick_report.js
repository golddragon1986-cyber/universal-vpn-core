(() => {
  const panel = document.getElementById("quick-apply");
  const summary = panel.querySelector("#quick-report-summary");
  const summaryRows = summary.tBodies[0];
  const status = panel.querySelector("#quick-report-status");
  const apply = panel.querySelector("#quick-report-apply");
  const speed = panel.querySelector("#quick-report-speed");
  const refresh = panel.querySelector("#quick-report-refresh");
  const output = panel.querySelector("#quick-report-speed-output");
  const speedRows = output.querySelector("tbody");
  const client = panel.querySelector("#quick-report-client");
  const clientStatus = panel.querySelector("#quick-report-client-status");
  let report, measuring = false, applying = false;
  const number = value => Number(value).toLocaleString(document.documentElement.lang);
  const scenarios = {all: "Всё через VPN", blocked: "Всё что заблокировано через VPN",
    "outside-ru": "Всё кроме России через VPN", whitelist: "Работа в Белые списки", custom: "Настроить"};

  async function request(path, body) {
    const response = await fetch(path, body ? {method: "POST", body} : {cache: "no-store"});
    const data = await response.json();
    if (!response.ok || data.ok === false) throw new Error(data.message || "Ошибка запроса");
    return data;
  }

  function labeledRow(body, label) {
    const row = body.insertRow();
    const heading = document.createElement("th");
    heading.scope = "row";
    heading.textContent = label;
    row.append(heading);
    return row;
  }

  function addDetail(cell, text) {
    const detail = document.createElement("small");
    detail.textContent = text;
    cell.append(detail);
  }

  function field(label, value, detail) {
    const cell = labeledRow(summaryRows, label).insertCell();
    cell.textContent = value;
    if (detail) addDetail(cell, detail);
  }

  async function update() {
    if (refresh.disabled) return;
    refresh.disabled = apply.disabled = speed.disabled = true;
    status.textContent = "Собираем отчёт…";
    try {
      report = await request("/api/quick-setup/report");
      const {routes, dns} = report;
      summaryRows.replaceChildren();
      field("Сценарий", report.scenario_name || scenarios[report.scenario] || report.scenario);
      field("Основной маршрут", report.main_route);
      if (window.quickSetupFailover().enabled)
        field("Автопереключение", "Будет настроено после применения");
      field("Маршруты в черновике", number(routes.draft));
      field("Из них для RouterOS", number(routes.planned));
      field("Ожидают применения на RouterOS", number(routes.pending),
        `Добавить ${number(routes.added)} · Изменить ${number(routes.updated)} · Удалить ${number(routes.removed)}`);
      if (dns.direct_sets?.length) {
        field("Режим DNS", "FakeIP");
        field("Правила без VPN", dns.direct_sets.join(", "));
      } else if (dns.real_suffixes.length) field("Правила RealIP", dns.real_suffixes.join(", ") + " · остальное FakeIP");
      else if (dns.mode === "real-ip") field("Имена для FakeIP в наборах", "0", "Используется RealIP");
      else field("Имена для FakeIP в наборах", "Около " + number(dns.fake_entries),
        dns.patterns ? "Шаблонов — " + number(dns.patterns) : "");
      const cache = dns.router_cache;
      if (dns.vpn_server_dns?.length) field("DNS для VPN-серверов", dns.vpn_server_dns.join(", "));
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

  function renderSpeedResult(cell, result, streams) {
    const speed = typeof result === "number" ? result : result?.mbps;
    if (speed != null) {
      const reading = document.createElement("strong");
      reading.textContent = number(speed) + " Мбит/с";
      cell.append(reading);
    } else if (typeof result === "string") {
      addDetail(cell, window.uiText(result));
      return;
    } else if (result.opened < streams) {
      cell.textContent = `Подключилось ${result.opened} из ${streams}`;
    } else {
      cell.textContent = `Завершилось ${result.completed} из ${streams} потоков`;
    }
    if (result.retries) addDetail(cell, `Повторов подключения — ${result.retries}`);
    for (const error of result.errors || []) addDetail(cell, window.uiText(error));
  }

  speed.addEventListener("click", async () => {
    if (!report || measuring || applying) return;
    const paths = ["scenario", "DIRECT", ...report.channels];
    measuring = apply.disabled = speed.disabled = true;
    speedRows.replaceChildren();
    output.hidden = false;
    try {
      for (const route of paths) {
        const label = route === "scenario" ? "Сценарий" :
          route === "DIRECT" ? "Напрямую (DIRECT)" : route.replace(/^CHANNEL-/, "");
        status.textContent = "Замер: " + label;
        const row = labeledRow(speedRows, label);
        try {
          const result = await request("/api/quick-setup/speed", new URLSearchParams({route}));
          for (const mode of result.results) {
            for (const pass of mode.passes) renderSpeedResult(row.insertCell(), pass, mode.streams);
          }
        } catch (error) {
          while (row.cells.length > 1) row.deleteCell(-1);
          const cell = row.insertCell();
          cell.colSpan = 4;
          cell.textContent = error.message;
        }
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
        action: "configuration_apply", revision: report.revision,
        quick_failover: JSON.stringify(window.quickSetupFailover())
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
          document.getElementById("quick-setup-exit").requestSubmit();
          return;
        }
      }
    } catch (error) { status.textContent = error.message; }
    finally { applying = false; report = null; }
  });

  refresh.addEventListener("click", update);
  panel.addEventListener("wizard-report-open", update);
})();
