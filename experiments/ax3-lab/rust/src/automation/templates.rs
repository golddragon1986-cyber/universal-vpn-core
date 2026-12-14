//! Field metadata mirrors vendor/panel/panel/scheduler.py::TEMPLATES (panel 0.7.3).
use serde_json::Value;
use std::sync::OnceLock;
pub(super) fn schema() -> &'static Value {
    static TEMPLATES: OnceLock<Value> = OnceLock::new();
    TEMPLATES.get_or_init(||serde_json::from_str(r#"{
  "check": {
    "name": "Проверка соединения",
    "inputs": {
      "address": {
        "type": "url",
        "label": "Адрес для проверки"
      },
      "channels": {
        "type": "choices",
        "default": []
      },
      "all_connections": {
        "type": "boolean",
        "default": false
      },
      "connection_status": {
        "type": "option",
        "label": "Состояние соединений",
        "options": {
          "all": "Все",
          "active": "Активные",
          "inactive": "Неактивные"
        },
        "default": "all"
      },
      "subscriptions": {
        "type": "choices",
        "default": []
      },
      "routes": {
        "type": "choices",
        "default": []
      },
      "timeout_seconds": {
        "type": "integer",
        "label": "Таймаут попытки, с",
        "min": 1,
        "max": 32,
        "default": 5
      },
      "retries": {
        "type": "integer",
        "label": "Повторов после сбоя",
        "min": 0,
        "default": 4
      },
      "max_parallel": {
        "type": "integer",
        "label": "Макс. одновременных проверок",
        "min": 1,
        "max": 30,
        "default": 3
      }
    },
    "outputs": {
      "success": "boolean",
      "time_ms": "integer",
      "successful_count": "integer",
      "failed_count": "integer",
      "empty_subscriptions_count": "integer"
    }
  },
  "profile_probe": {
    "name": "Проверка серверов профиля",
    "help": "Добавляйте группы и отдельные серверы в пул. При значении 1 серверы проверяются по очереди, при 4 — до четырёх одновременно. Отбор начинается после завершения всей серии.",
    "inputs": {
      "sources": {
        "type": "sources",
        "label": "Группы и серверы",
        "default": []
      },
      "profile": {
        "type": "profile",
        "label": "Профиль подписки",
        "default": ""
      },
      "group": {
        "type": "group",
        "label": "Группа балансировки",
        "default": ""
      },
      "address": {
        "type": "probe_url",
        "label": "Адрес для проверки",
        "default": ""
      },
      "mode": {
        "type": "option",
        "label": "Оценка задержки",
        "options": {
          "burst": "По серии замеров",
          "simple": "По последнему замеру"
        },
        "default": "burst"
      },
      "parallel": {
        "type": "integer",
        "label": "Одновременных проверок",
        "min": 1,
        "max": 16,
        "default": 4
      },
      "timeout_ms": {
        "type": "integer",
        "label": "Таймаут, мс",
        "min": 1,
        "max": 60000,
        "default": 5000
      },
      "sampling": {
        "type": "integer",
        "label": "Размер выборки",
        "min": 1,
        "max": 128,
        "default": 3
      }
    },
    "outputs": {
      "success": "boolean",
      "successful_count": "integer",
      "failed_count": "integer",
      "time_ms": "integer"
    }
  },
  "profile_rank": {
    "name": "Отбор серверов профиля",
    "help": "По серии замеров сравнивается разброс задержки, при равенстве — средняя задержка. По последнему замеру выигрывает меньшая задержка. Пороги могут расширить пул сверх цели. Оставьте их пустыми, чтобы ограничить размер пула.",
    "inputs": {
      "probe_step": {
        "type": "probe_step",
        "label": "Шаг проверки"
      },
      "expected": {
        "type": "integer",
        "label": "Целевой размер пула",
        "min": 0,
        "default": 1
      },
      "max_rtt_ms": {
        "type": "number",
        "label": "Максимальная задержка, мс",
        "min": 0,
        "max": 60000,
        "default": 0
      },
      "tolerance": {
        "type": "number",
        "label": "Допустимая доля ошибок, %",
        "min": 0,
        "max": 100,
        "default": 0
      },
      "fallback": {
        "type": "fallback",
        "label": "Резервный сервер",
        "default": ""
      },
      "baselines": {
        "type": "delays",
        "label": "Пороги расширения пула, мс",
        "default": []
      },
      "costs": {
        "type": "weights",
        "label": "Поправки по серверам",
        "default": {}
      }
    },
    "outputs": {
      "success": "boolean",
      "selected_count": "integer",
      "changed": "boolean"
    }
  },
  "channel": {
    "name": "Смена активного канала",
    "inputs": {
      "route": {
        "type": "route",
        "label": "Основной маршрут"
      }
    },
    "outputs": {
      "success": "boolean"
    }
  },
  "scenario": {
    "name": "Смена активного сценария",
    "inputs": {
      "scenario": {
        "type": "scenario",
        "label": "Сценарий"
      }
    },
    "outputs": {
      "success": "boolean",
      "job_id": "integer"
    }
  },
  "failover_transition": {
    "name": "Смена сценария и маршрута",
    "managed": true,
    "inputs": {
      "route": {
        "type": "route",
        "label": "Основной маршрут"
      },
      "scenario": {
        "type": "scenario",
        "label": "Сценарий"
      },
      "source_scenario": {
        "type": "scenario",
        "label": "Исходный сценарий"
      }
    },
    "outputs": {
      "success": "boolean",
      "job_id": "integer"
    }
  },
  "active_scenario": {
    "name": "Прочитать активный сценарий",
    "inputs": {},
    "outputs": {
      "scenario": "scenario"
    }
  },
  "subscription_status": {
    "name": "Проверка лимита и срока подписки",
    "inputs": {
      "subscription": {
        "type": "subscription",
        "label": "Подписка"
      }
    },
    "outputs": {
      "known": "boolean",
      "limit_reached": "boolean",
      "expired": "boolean",
      "ended": "boolean",
      "usable": "boolean",
      "used_bytes": "integer",
      "limit_bytes": "integer",
      "remaining_bytes": "integer",
      "remaining_mib": "integer",
      "remaining_seconds": "integer",
      "expires_at": "integer"
    }
  },
  "subscription_state": {
    "name": "Включение и отключение подписки",
    "inputs": {
      "subscription": {
        "type": "subscription",
        "label": "Подписка"
      },
      "enabled": {
        "type": "boolean",
        "label": "Действие",
        "options": {
          "true": "Включить",
          "false": "Отключить"
        }
      }
    },
    "outputs": {
      "success": "boolean"
    }
  },
  "subscription_switch": {
    "name": "Смена подписки",
    "managed": true,
    "inputs": {
      "source_subscription": {
        "type": "subscription",
        "label": "Основная подписка"
      },
      "target_subscription": {
        "type": "subscription",
        "label": "Резервная подписка"
      },
      "target_route": {
        "type": "route",
        "label": "Резервный балансировщик"
      }
    },
    "outputs": {
      "success": "boolean"
    }
  }
}"#).expect("built-in templates"))
}
