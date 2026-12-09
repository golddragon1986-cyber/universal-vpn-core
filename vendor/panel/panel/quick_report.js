(() => {
  const panel = document.getElementById("quick-apply");
  const summary = panel.querySelector("#quick-report-summary");
  const summaryRows = summary.tBodies[0];
  const status = panel.querySelector("#quick-report-status");
  const apply = panel.querySelector("#quick-report-apply");
  const speed = panel.querySelector("#quick-report-speed");
  const stop = panel.querySelector("#quick-report-speed-stop");
  const refresh = panel.querySelector("#quick-report-refresh");
  const output = panel.querySelector("#quick-report-speed-output");
  const speedRows = output.querySelector("tbody");
  const client = panel.querySelector("#quick-report-client");
  const clientStatus = panel.querySelector("#quick-report-client-status");
  let report, measurement, applying = false;
  const number = value => Number(value).toLocaleString(document.documentElement.lang);
  const scenarios = {all: "Всё через VPN", blocked: "Всё что заблокировано через VPN",
    "outside-ru": "Всё кроме России через VPN", whitelist: "Работа в Белые списки", custom: "Настроить"};

  function mainRouteName() {
    return report.main_route === "DIRECT" ? "Напрямую (DIRECT)" :
      report.main_route_name || report.main_route;
  }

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
    return cell;
  }

  async function loadContainerCount(cell, geoipPending) {
    try {
      const {total} = await request("/api/container-route-total");
      if (!cell.isConnected) return;
      cell.textContent = total == null ? "—" : number(total);
      if (total == null && geoipPending) addDetail(cell, "Нужен локальный файл GeoIP.dat.");
    } catch {
      if (cell.isConnected) cell.textContent = "Нет данных";
    }
  }

  async function update() {
    if (refresh.disabled || measurement || applying) return;
    refresh.disabled = apply.disabled = speed.disabled = true;
    status.textContent = "Собираем отчёт…";
    try {
      report = await request("/api/quick-setup/report");
      const {routes, dns} = report;
      summaryRows.replaceChildren();
      field("Сценарий", report.scenario_name || scenarios[report.scenario] || report.scenario);
      field("Основной маршрут", mainRouteName());
      if (window.quickSetupFailover().enabled)
        field("Автопереключение", "Будет настроено после применения");
      if (report.scenario_rules != null) field("Правила сценария", number(report.scenario_rules));
      void loadContainerCount(field("Маршруты внутри контейнера", "Подсчёт…"), report.geoip_pending);
      field("Маршруты для RouterOS", number(routes.planned), routes.capture ? "Включая перехват 0.0.0.0/0" : "");
      field("Ожидают применения на RouterOS", number(routes.pending),
        `Добавить ${number(routes.added)} · Изменить ${number(routes.updated)} · Удалить ${number(routes.removed)}`);
      field("Режим DNS", dns.mode === "real-ip" ? "RealIP" : "FakeIP");
      if (dns.direct_sets?.length) {
        field("Правила без VPN", dns.direct_sets.join(", "));
      } else if (dns.real_suffixes.length) field("Правила RealIP", dns.real_suffixes.join(", ") + " · остальное FakeIP");
      else if (dns.mode !== "real-ip" && dns.fake_entries != null) field("Имена для FakeIP в наборах", "Около " + number(dns.fake_entries),
        dns.patterns ? "Шаблонов — " + number(dns.patterns) : "");
      const cache = dns.router_cache;
      if (dns.vpn_server_dns?.length) field("DNS для VPN-серверов", dns.vpn_server_dns.join(", "));
      field("Кеш DNS RouterOS, занято / лимит", cache["cache-used"] != null && cache["cache-size"] != null
        ? number(cache["cache-used"]) + " / " + number(cache["cache-size"]) + " КиБ" : "Нет данных");
      field("Устройство настройки", report.client);
      summary.hidden = false;
      status.textContent = routes.blocked ? "Применение заблокировано. Порог — 10 000 маршрутов или изменений RouterOS." :
        routes.warning ? "Больше 1 000 маршрутов или изменений. Применение может нагрузить CPU и память RouterOS." : "";
      apply.disabled = routes.blocked || applying || Boolean(measurement);
      speed.disabled = Boolean(measurement) || applying;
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

  stop.addEventListener("click", async () => {
    const run = measurement;
    if (!run || run.stopped) return;
    run.stopped = true;
    stop.disabled = true;
    status.textContent = "Останавливаем измерение…";
    const cancel = () => request("/api/quick-setup/speed/stop", new URLSearchParams({run_id: run.id}));
    try {
      const {stopping} = await cancel();
      if (!stopping && measurement === run) {
        await new Promise(resolve => setTimeout(resolve, 200));
        if (measurement === run) await cancel();
      }
    } catch {
      if (measurement === run) status.textContent = "Ожидаем завершения текущего замера…";
    }
  });

  speed.addEventListener("click", async () => {
    if (!report || measurement || applying) return;
    const run = {id: Array.from(crypto.getRandomValues(new Uint8Array(16)),
                               value => value.toString(16).padStart(2, "0")).join(""), stopped: false};
    measurement = run;
    const label = mainRouteName();
    refresh.disabled = apply.disabled = speed.disabled = true;
    speed.hidden = true;
    stop.hidden = stop.disabled = false;
    speedRows.replaceChildren();
    output.hidden = false;
    status.textContent = "Замер: " + label;
    const row = labeledRow(speedRows, label);
    try {
      const result = await request("/api/quick-setup/speed", new URLSearchParams({route: "selected", run_id: run.id}));
      run.stopped ||= Boolean(result.canceled);
      for (const streams of [1, 4]) {
        const passes = result.results.find(mode => mode.streams === streams)?.passes || [];
        for (let index = 0; index < 2; index++) {
          const cell = row.insertCell();
          if (passes[index] == null) cell.textContent = "—";
          else renderSpeedResult(cell, passes[index], streams);
        }
      }
    } catch (error) {
      while (row.cells.length > 1) row.deleteCell(-1);
      const cell = row.insertCell();
      cell.colSpan = 4;
      cell.textContent = error.message;
    } finally {
      measurement = null;
      stop.hidden = true;
      speed.hidden = false;
      refresh.disabled = false;
      await update();
      if (run.stopped && report && !report.routes.blocked) status.textContent = "Измерение остановлено.";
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
    if (!report || report.routes.blocked || applying || measurement) return;
    applying = apply.disabled = speed.disabled = true;
    status.textContent = "Применяем конфигурацию…";
    try {
      const data = await request("/api/actions/queue", new URLSearchParams({
        action: "configuration_apply", revision: report.revision,
        quick_failover: JSON.stringify(window.quickSetupFailover())
      }));
      await window.waitForPanelJob(data.job_id, {
        timeout: 15 * 60 * 1000,
        failureMessage: "Не удалось применить конфигурацию",
        missingMessage: "Задание применения не найдено",
        onUpdate: job => { if (job.message) status.textContent = job.message; },
        onUnavailable: () => { status.textContent = "Ожидаем связь с панелью…"; },
      });
      document.getElementById("quick-setup-exit").requestSubmit();
    } catch (error) { status.textContent = error.message; }
    finally { applying = false; report = null; }
  });

  refresh.addEventListener("click", update);
  panel.addEventListener("wizard-report-open", update);
})();
