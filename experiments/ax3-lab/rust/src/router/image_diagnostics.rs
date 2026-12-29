//! Public diagnostics contain allowlisted fields only. Never return router
//! responses, credentials, command text, settings or network addresses.
use super::*;

pub(crate) fn issue(code: &str) -> Value {
    let (scope, message, action, message_en, action_en) = match code {
        "UPD_DRAFT" => ("panel",
            "Открыт черновик или запланирован переход.",
            "Примените или отмените изменения в верхней панели. Если идёт восстановление, завершите его.",
            "A draft, restore or switch is pending.",
            "Apply or discard the changes in the toolbar. Finish any restore."),
        "UPD_BUSY" => ("panel",
            "Идёт другое изменение.",
            "Дождитесь завершения задач в «Журнале действий» и проверьте снова.",
            "Another change is active.",
            "Wait for the action log to settle, then recheck."),
        "UPD_VETH" => ("panel",
            "Изменение настроек RouterOS не завершено.",
            "Проверьте VETH и задание uvpn-main-veth-change в WinBox. Завершите изменение сети перед обновлением.",
            "RouterOS network changes are pending.",
            "Check VETH and uvpn-main-veth-change in WinBox. Finish the network change."),
        "UPD_STATE" => ("panel",
            "Рабочая конфигурация не читается.",
            "Проверьте том /etc/mihomo и файл native/active.json. Сохраните данные, восстановите конфигурацию из рабочей копии.",
            "Cannot read the active configuration.",
            "Check /etc/mihomo and native/active.json. Preserve data before restoring a working backup."),
        "UPD_PENDING" => ("panel",
            "Супервизор ещё не завершил обновление компонента.",
            "Проверьте диагностику компонентов. Не удаляйте журнал и файлы отката.",
            "The supervisor has a pending update.",
            "Check component diagnostics. Keep the journal and rollback files."),
        "UPD_HEALTH" => ("core",
            "Ядро не подтвердило готовность.",
            "Проверьте в «Журналах» запуск Mihomo, интерфейс Meta и активный канал. При сбое компонента верните рабочую сборку.",
            "Core readiness failed.",
            "Check Mihomo startup, the Meta interface and active channel in Logs. Restore the last working component if needed."),
        "IMG_HOST" => ("router",
            "Не удалось определить штатную установку.",
            "Проверьте имя universal-vpn-core, uvpn-main-veth, переменные REST и монтирование диска. Для официального образа доступно меню versions.rsc.",
            "Managed installation not detected.",
            "Check universal-vpn-core, uvpn-main-veth, REST settings and the mounted disk. Official images can use versions.rsc."),
        "ROS_AUTH" => ("router",
            "RouterOS отклонила доступ панели.",
            "Проверьте пользователя uvpn-main-panel, группу uvpn-main-rest и доступ HTTPS с адреса VETH. Не расширяйте права автоматически.",
            "RouterOS denied access.",
            "Check uvpn-main-panel, uvpn-main-rest and HTTPS access from VETH. Avoid automatic privilege changes."),
        "ROS_LINK" => ("router",
            "Нет подтверждённого соединения с RouterOS.",
            "Проверьте шлюз VETH, www-ssl, сертификат и часы роутера. При обрыве во время установки сначала проверьте номер задания.",
            "RouterOS connection unavailable.",
            "Check VETH gateway, www-ssl, certificate and clock. After a lost reply check the job ID first."),
        "ROS_LAYOUT" => ("router",
            "Пути или том данных не соответствуют установке.",
            "Проверьте root-dir на постоянном диске и отдельный том uvpn-main с правом записи в /etc/mihomo. Не удаляйте старый каталог.",
            "Unexpected paths or data volume.",
            "Check persistent root-dir and a separate writable uvpn-main mount at /etc/mihomo. Keep the old directory."),
        "ROS_BINDINGS" => ("router",
            "Параметры контейнера не позволяют повторить запуск.",
            "Проверьте выделенный VETH, списки uvpn-main, команду запуска и дополнительные монтирования. Сверьте с установщиком своей версии.",
            "Container settings cannot be reproduced.",
            "Check dedicated VETH, uvpn-main lists, command and extra mounts against your installer."),
        "ROS_REGISTRY_AUTH" => ("source",
            "При пустом адресе реестра RouterOS не подтверждает отсутствие учётных данных.",
            "Проверьте логин и пароль реестра в WinBox. Если оба пустые, укажите https://registry-1.docker.io или выберите GitHub TAR.",
            "RouterOS cannot confirm that registry credentials are empty when the URL is unset.",
            "Check username and password in WinBox. If both are empty, set https://registry-1.docker.io or use GitHub TAR."),
        "ROS_REGISTRY" => ("source",
            "Реестр RouterOS занят другой настройкой.",
            "Выберите GitHub TAR при наличии места под второй образ. Сохраните настройки другого реестра.",
            "RouterOS uses a different registry.",
            "Choose GitHub TAR if there is space for another image. Preserve custom registry settings."),
        "ROS_STORAGE" => ("router",
            "Хранилище образа недоступно или используется совместно.",
            "Проверьте доступность и свободное место на диске root-dir, режим записи и layer-dir. Не очищайте общий кеш слоёв.",
            "Image storage unavailable or shared.",
            "Check storage at root-dir, free space, write access and layer-dir. Keep shared layers."),
        "ROS_FETCH" => ("router",
            "Проверка Fetch из панели не пройдена.",
            "Если нужен Fetch, проверьте его доступность на роутере. При установке можно скачать задание для администратора.",
            "Panel Fetch probe failed.",
            "Check RouterOS Fetch availability. A standalone administrator job is available during installation."),
        "IMG_ACTIVE" => ("job",
            "Обновление образа ещё выполняется.",
            "Не запускайте вторую установку. Сверьте этап и номер задания, затем повторите проверку.",
            "An image job is in progress.",
            "Do not resubmit. Check job ID and stage, then recheck."),
        "IMG_RECEIPT" => ("job",
            "На роутере остался диск или файл uvpn-upgrade.",
            "Проверьте /system script job и uvpn-upgrade/state.txt в WinBox. Если там есть резерв, не удаляйте его и не перезагружайте роутер.",
            "uvpn-upgrade is still present.",
            "Inspect /system script job and uvpn-upgrade/state.txt in WinBox. Preserve any backup and keep power on."),
        "IMG_LEFTOVER" => ("job",
            "Остался временный контейнер или каталог второго экземпляра.",
            "Сверьте имена uvpn-usb-next, uvpn-usb-previous, uvpn-check-ram, root-dir и ID с журналом. Сохраните рабочий экземпляр и резерв.",
            "An extra container or staging directory remains.",
            "Compare uvpn-usb-next, uvpn-usb-previous, uvpn-check-ram, root-dir and IDs with the log. Preserve the running instance and rescue copy."),
        "IMG_RECOVERY" => ("job",
            "Восстановление требует проверки в WinBox.",
            "Не перезагружайте роутер и не удаляйте uvpn-upgrade. Проверьте прежний контейнер, сохранённый TAR и журнал RouterOS до повторного запуска.",
            "Recovery requires inspection in WinBox.",
            "Keep power on and preserve uvpn-upgrade. Check the original container, backup TAR and RouterOS logs before retrying."),
        "IMG_UNKNOWN" => ("job",
            "Итог задания не подтверждён.",
            "Не повторяйте установку вслепую. Сверьте номер с image-update.txt, контейнер и ID в WinBox. Повторите проверку готовности.",
            "Job outcome unconfirmed.",
            "Do not replay. Compare job ID with image-update.txt and the live container ID in WinBox. Recheck readiness."),
        "IMG_SPACE" => ("storage",
            "Не хватает места на диске контейнера.",
            "Сверьте расчёт ниже. Освободите место на томе root-dir без удаления данных и резервов или выберите меньший совместимый образ.",
            "Insufficient space on the container disk.",
            "Review the figures. Free space at root-dir without deleting data or backups, or choose a smaller compatible image."),
        "IMG_RAM" => ("storage",
            "Недостаточно ОЗУ для выбранного способа.",
            "Проверьте лимиты и расход ОЗУ. Завершите лишние задачи или освободите место для второго образа. Не перезагружайте при активном резерве.",
            "Not enough memory for this method.",
            "Check memory usage and limits. Stop unnecessary tasks or make space for a second image. Keep power on during a RAM backup."),
        "IMG_BACKUP" => ("job",
            "Не удалось проверить снимок для возврата.",
            "Проверьте размер контейнера и доступную ОЗУ. Освободите место для второго образа на том же диске.",
            "Rollback snapshot verification failed.",
            "Check container size and free RAM. Make room for a second image on the same volume."),
        "IMG_SWITCH" => ("job",
            "Переключение контейнеров не завершилось штатно.",
            "Сверьте работающий экземпляр, его ID и start-on-boot в WinBox. Проверьте журнал до новой попытки.",
            "Container switch did not complete normally.",
            "Verify the running instance, its ID and start-on-boot in WinBox. Review the log before retrying."),
        "IMG_STARTUP" => ("job",
            "Новая версия не подтвердила запуск.",
            "Проверьте журнал контейнера, запуск Mihomo, лимиты памяти и совместимость настроек. При откате оставьте рабочую версию.",
            "New version did not confirm startup.",
            "Check container and Mihomo logs, memory limits and configuration compatibility. Keep the restored version."),
        "IMG_STALE" => ("plan",
            "Параметры установки или выбранного выпуска изменились.",
            "Обновите список версий и заново проверьте целевую версию, диск и способ загрузки.",
            "Installation or release changed.",
            "Refresh versions and recheck target, disk and source."),
        "IMG_MIGRATION" => ("plan",
            "Автоматический перенос настроек не подтверждён.",
            "Выберите выпуск с совместимым форматом данных или воспользуйтесь процедурой миграции. Не меняйте том вслепую.",
            "No compatible data migration.",
            "Choose a release with a compatible data format or use a migration procedure. Preserve the data volume."),
        "IMG_INTEGRITY" => ("plan",
            "Не подтверждены образ, манифест или контрольная сумма.",
            "Снова запросите официальный выпуск для своей архитектуры и варианта Full или UPX. Не отключайте проверку целостности.",
            "Image, manifest or digest validation failed.",
            "Refresh the official release for this architecture and variant. Keep integrity checks enabled."),
        "NET_GITHUB" => ("source",
            "Не удалось получить выпуск GitHub.",
            "Проверьте DNS, время роутера, HTTPS к api.github.com, github.com и release-assets.githubusercontent.com. Обновите список.",
            "GitHub release unavailable.",
            "Check DNS, clock and HTTPS to api.github.com, github.com and release-assets.githubusercontent.com. Refresh versions."),
        "NET_DOCKER" => ("source",
            "Нет прямого доступа к образу Docker Hub.",
            "Проверьте DNS без FakeIP для auth.docker.io, registry-1.docker.io и CDN. Если есть место для второго экземпляра, выберите GitHub TAR.",
            "Direct Docker Hub access failed.",
            "Check non-FakeIP DNS for auth.docker.io, registry-1.docker.io and CDN. Try GitHub TAR if there is room."),
        "NET_LIMIT" => ("source",
            "Источник временно ограничил запросы.",
            "Подождите до снятия ограничения. Не запускайте проверку в цикле.",
            "Provider rate limit reached.",
            "Wait for the quota to reset. Do not retry in a loop."),
        "IMG_DOWNLOAD" => ("source",
            "Образ не удалось загрузить или распаковать.",
            "Проверьте DNS и HTTPS на самом роутере, место и журнал контейнера. Выберите другой доступный источник и проверьте повторно.",
            "Image download or extraction failed.",
            "Check DNS and HTTPS on the router, storage and container log. Recheck with another available source."),
        "IMG_PREFLIGHT" => ("router",
            "RouterOS не подтвердила предварительную проверку.",
            "Проверьте пакет container, его версию, права REST и журнал RouterOS. Сохраните отчёт диагностики.",
            "RouterOS preflight was not confirmed.",
            "Check container package, version, REST permissions and RouterOS log. Save the diagnostic report."),
        _ => return issue("IMG_PREFLIGHT"),
    };
    json!({"code":code,"scope":scope,"message":message,"action":action,
        "message_en":message_en,"action_en":action_en,"blocking":true})
}

pub(crate) fn error_issue(e:&str) -> Value {
    let code = match e {
        STALE => "IMG_STALE",
        HOST_ERROR => "IMG_HOST",
        INVALID => "IMG_INTEGRITY",
        MEMORY => "IMG_RAM",
        STATE => "IMG_UNKNOWN",
        _ if e.contains("частоту") || e.contains("лимит Docker") => "NET_LIMIT",
        _ if e.contains("изменил") || e.contains("Проверьте доступные версии заново") => "IMG_STALE",
        _ if e.contains("миграци") || e.contains("переносом") => "IMG_MIGRATION",
        _ if e.contains("другой образ") || e.contains("сумм") || e.contains("подтвердить выпуск") => "IMG_INTEGRITY",
        _ if e.contains("GitHub") => "NET_GITHUB",
        _ if e.contains("Docker") || e.contains("docker.io") => "NET_DOCKER",
        _ if e.contains("черновик") => "UPD_DRAFT",
        _ if e.contains("завершения активных задач") || e.contains("Панель занята") => "UPD_BUSY",
        _ if e.contains("ядра") => "UPD_HEALTH",
        _ if e.contains("незавершённое") => "IMG_RECEIPT",
        _ if e.contains("второго образа") || e.contains("диске контейнера") || e.contains("места на носителе") => "IMG_SPACE",
        _ if e.contains("ОЗУ") || e.contains("RAM-диск") => "IMG_RAM",
        _ if e.contains("прав") && e.contains("RouterOS") => "ROS_AUTH",
        _ if e.contains("соединения с RouterOS") || e.contains("сертификат") || e.contains("ожидания RouterOS") => "ROS_LINK",
        _ if e.starts_with("ROS_") || e.starts_with("IMG_") || e.starts_with("UPD_") => e,
        _ => "IMG_PREFLIGHT",
    };
    issue(code)
}

pub(super) fn denial(reason:&str) -> &'static str {
    // CHR 7.25.3 appends " (:error; line 139)" to script errors. Discard
    // the source location before matching, and never relay arbitrary text.
    let reason=reason.split_once(" (:error;").map_or(reason,|(message,_)|message);
    match reason {
        "RAM update already active or recovery pending" | "temporary directory busy" => "IMG_RECEIPT",
        "unfinished USB update" | "USB target exists" | "runner mounts already exist" => "IMG_LEFTOVER",
        "unexpected root" | "unexpected data location" | "missing data volume" | "data volume changed" => "ROS_LAYOUT",
        "not a dedicated VETH" | "unexpected bindings" | "unsupported container options" |
        "unsupported override" | "unexpected boot command" | "missing DNS" => "ROS_BINDINGS",
        "source changed" | "USB installation changed" | "internal root changed" | "panel changed" => "IMG_STALE",
        "registry credentials without URL" => "ROS_REGISTRY_AUTH",
        "different registry" => "ROS_REGISTRY",
        "other image download" => "UPD_BUSY",
        "USB space changed" | "invalid image size or insufficient disk" => "IMG_SPACE",
        "insufficient memory" => "IMG_RAM",
        "shared storage" | "persistent disk missing" | "USB path in use" | "layer cache is on another disk" |
        "custom layer storage" | "an active writable USB ext4 volume is required" | "shared layer storage" => "ROS_STORAGE",
        _ => "IMG_PREFLIGHT",
    }
}

pub(super) fn preflight(script:&str) -> Checked<String> {
    let checks = script.split_once(":onerror uxWhy in={").ok_or(STATE)?.0;
    Ok(format!("{{\n:onerror uxPreError in={{\n{checks}\n:put \"validated\"\n}}\n}} do={{:put (\"denied|\" . [:tostr $uxPreError])}}\n}}"))
}

pub(super) fn verify(api:&Session,script:&str) -> Checked<()> {
    let reply=execute(api,&preflight(script)?,true)?;
    match reply.trim().strip_prefix("denied|") {
        Some(e) => Err(denial(e)),
        None if reply=="validated" => Ok(()),
        _ => Err("IMG_PREFLIGHT"),
    }
}

pub(super) fn local_issues(state: &Value) -> Vec<Value> {
    let mut list=Vec::new();
    if state["staged"].is_object() || !state["view"]["draft"].is_null()
        || state["restore"].is_object() || state["planned"].is_string() {
        list.push(issue("UPD_DRAFT"));
    }
    if crate::veth::moving() || Path::new("/etc/mihomo/native/router-pending.json").exists() {
        list.push(issue("UPD_VETH"));
    }
    if crate::upgrade::pending() { list.push(issue("UPD_PENDING")); }
    if crate::queue::busy() || crate::system::packages_busy() || crate::components::component_busy() {
        list.push(issue("UPD_BUSY"));
    }
    if busy() { list.push(issue("IMG_ACTIVE")); }
    list
}

pub(super) fn reason(log:&Value) -> Value {
    let code=match log["reason"].as_str().unwrap_or("") {
        "ram"=>"IMG_RAM","disk"=>"IMG_SPACE","direct"=>"NET_DOCKER",
        "integrity"=>"IMG_INTEGRITY","startup"=>"IMG_STARTUP","backup"|"verifier"=>"IMG_BACKUP",
        "download"=>"IMG_DOWNLOAD","switch"=>"IMG_SWITCH","recovery"=>"IMG_RECOVERY",
        "unfinished"=>"IMG_UNKNOWN",
        _=>return Value::Null,
    };
    let mut v=issue(code);
    v["blocking"]=false.into();
    v
}

fn host(api:&Session,report:&mut Value,issues:&mut Vec<Value>) -> Checked<()> {
    if !busy() {
        let code=execute(api,include_str!("image_readiness.rsc"),true)?;
        if code!="LOCAL_OK" { issues.push(issue(&code)); }
    }
    let raw = execute(api,RECEIPT,true)?;
    if raw!="none" {
        if let Ok(receipt)=parse(&raw) {
            report["job"]=json!({"id":receipt.id,"stage":receipt.phase});
        }
        if !busy() && !issues.iter().any(|i|i["code"]=="IMG_RECEIPT") {
            issues.push(issue("IMG_RECEIPT"));
        }
    }
    if let Some(log)=execute(api,HISTORY,true).ok().and_then(|text| history(&text,None)) {
        report["last_issue"]=reason(&log);
        report["last"]=log;
    }
    let (_,bytes,free)=snapshot(api)?;
    let limits=StagingDisk::probe(api,free)?;
    report["capacity"]=json!({"ram":free,"total":limits.total,"disk":limits.disk,"data":limits.data,
        "bytes":bytes,"side_by_side":limits.staging.is_some()});
    if limits.disk.min(limits.data)<MIB { issues.push(issue("IMG_SPACE")); }
    if free<32*MIB && !issues.iter().any(|i|i["code"]=="IMG_RAM") { issues.push(issue("IMG_RAM")); }
    if bytes>96*MIB && limits.staging.is_none() { issues.push(issue("ROS_STORAGE")); }
    Ok(())
}

pub(crate) fn diagnose() -> Value {
    let mut report=json!({"ok":true,"schema":1,"panel":crate::native::PANEL_VERSION,
        "base":build(),"platform":platform().unwrap_or_default(),"busy":busy()});
    let mut issues=match crate::native::read(crate::native::ACTIVE) {
        Ok(state)=>local_issues(&state),
        Err(_)=>vec![issue("UPD_STATE")],
    };
    if !supported() || legacy() {
        issues.push(issue("IMG_HOST"));
    } else {
        if let Err(e)=Session::new().and_then(|api|host(&api,&mut report,&mut issues)) {
            issues.push(error_issue(e));
        }
        if !busy() && crate::migrate083::health()["ready"]!=true {
            issues.push(issue("UPD_HEALTH"));
        }
    }
    report["image_ready"]=issues.is_empty().into();
    report["issues"]=issues.into();
    report["components"]=crate::upgrade::diagnostics().into();
    report
}
