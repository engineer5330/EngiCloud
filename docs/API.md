# Предложение контракта Core

Это проект будущего контракта. В v0.1 нет HTTP-сервера и открытых сокетов. Клиентские интерфейсы находятся в [contracts.ts](../web/src/services/api/contracts.ts). Транспортный адаптер преобразует датированные записи и единицы в [типы UI](../web/src/types/index.ts).

## REST · /api/v1

| Метод и путь | Назначение |
| --- | --- |
| POST /auth/login, POST /auth/logout, GET /auth/session | Создать, завершить или проверить сеанс |
| PATCH /account, POST /account/password | Профиль и изменение пароля |
| GET /sessions, DELETE /sessions/{id} | Список сеансов и отзыв |
| POST /account/2fa/enroll, POST /account/2fa/verify, DELETE /account/2fa | Управление вторым фактором |
| GET /tokens, POST /tokens, DELETE /tokens/{id} | Управление ключами с ограниченными правами |
| GET /servers, POST /servers | Список и создание узла |
| GET /servers/{id}, PATCH /servers/{id}, DELETE /servers/{id} | Чтение, частичное обновление и удаление |
| POST /servers/{id}/enrollments | Выпуск одноразового приглашения агента |
| GET /metrics/current | Снимки доступных узлов и время последних данных отключённых |
| GET /metrics/history?serverId=de-01&range=6h&points=121 | Ограниченная выборка, без serverId — ряды парка |
| GET /servers/{id}/traffic?timezone=UTC | Периоды и счётчики RX/TX |
| GET /incidents?status=active&cursor=… | События, фильтры и следующая страница |
| GET /incidents/{id}, POST /incidents/{id}/acknowledge | Подробности и идемпотентное подтверждение |
| GET /settings, PATCH /settings | Параметры панели и предпочтения пользователя |
| POST /agent/enroll, POST /agent/samples | Отдельная регистрация агента и приём пакетов |

JSON в UTF-8, время в миллисекундах Unix, длительности в миллисекундах. Метрики ресурсов в процентах от 0 до 100. RX означает входящий трафик со стороны узла. В примерах показаны сокращённые DTO.

```json
{
  "id": "de-01",
  "name": "DE-01",
  "ip": "192.0.2.10",
  "status": "online",
  "country": "DE",
  "city": "Frankfurt",
  "provider": "Hetzner",
  "tags": ["production", "web"],
  "maintenance": false,
  "notifications": true,
  "quota": { "gb": 10000, "day": 1, "direction": "total" }
}
```

```json
{
  "id": "event-42",
  "serverId": "nl-01",
  "type": "cpu",
  "severity": "warning",
  "value": 94,
  "started": 1797465000000,
  "status": "active"
}
```

Статусы узла — online, warning, offline, maintenance. Для квоты доступны rx, tx и total. Инциденты переходят из active в acknowledged или resolved. Закрытые записи получают ended. Типы событий — offline, online, cpu, memory, disk, traffic, reboot. Уровни — info, warning, critical.

Ответы используют 200, 201 и 204. Ошибка содержит код, сообщение и при необходимости поля ввода. Зарезервированы 400, 401, 403, 404, 409, 422, 429 и 5xx. В production Core должен проверять права на каждую операцию. Секреты должны передаваться отдельно от общих настроек и исключаться из снимков, URL и журналов.

## WebSocket · /ws

После аутентификации клиент запрашивает подписку на нужные узлы. Сервер отправляет события с порядковым номером и отметкой времени. Пример пакета с сетевыми скоростями в MB/s и счётчиком за месяц в MB.

```json
{
  "type": "metrics.sample",
  "seq": 924,
  "time": 1797465600000,
  "serverId": "de-01",
  "data": {
    "cpu": 26.2, "memory": 54.1, "disk": 38.4,
    "rx": 3.42, "tx": 1.11, "load": 2.08,
    "read": 4.1, "write": 0.84, "swap": 6.1,
    "month": { "rx": 4102345, "tx": 1543842 }
  }
}
```

- `metrics.sample` обновляет снимок и последний интервал истории.
- `server.created`, `server.updated`, `server.deleted`, `server.status` меняют инвентарь и доступность.
- `incident.opened`, `incident.acknowledged`, `incident.resolved` обновляют журнал и счётчик уведомлений.
- `ping` и `pong` контролируют доступность соединения. При пропуске seq клиент восстанавливает актуальный снимок через REST, при разрыве повторяет подключение с ограниченной экспоненциальной задержкой.
