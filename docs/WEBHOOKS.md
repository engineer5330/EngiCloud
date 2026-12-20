# Webhooks EngiCloud

В разделе **Уведомления → Каналы** создайте Webhook, задайте имя, HTTPS URL своего обработчика, случайный секрет подписи от 16 байт, тайм-аут от 1 до 30 секунд и число повторов от 0 до 8. Рекомендуется независимый случайный ключ из 32 байт, закодированный для передачи как текст. Сохраните тот же текст в защищённой конфигурации приёмника. Выберите события и уровни, подтвердите паролем панели. Полный адрес и ключ доступны Core только после расшифровки. Обрабатывайте тестовое событие отдельно от рабочих.

Core делает POST с `Content-Type: application/json`. Схема 1 использует строковые идентификаторы, миллисекунды Unix и длительность в миллисекундах. Пример тела для вымышленного события

```json
{
  "schemaVersion": 1, "eventId": "104", "eventType": "cpu",
  "timestamp": 1772442000000, "severity": "critical",
  "incidentId": "61", "status": "active",
  "serverId": "node-a", "serverName": "Example",
  "metric": "cpu", "value": 98.4, "threshold": 95,
  "duration": 120000, "dashboardUrl": "https://panel.example.org/projects/engicloud/"
}
```

Необязательные поля включают `monitorId`, `name`, `started`, `resource`, `peak`, `city`, `country`, `failures`, `lastSuccess` и `host` (только имя узла HTTP без пути и параметров). Идентификатор события сохраняется у напоминаний. Для `test` и `summary` инцидента нет. Приватный режим исключает названия, расположение, узел и ресурс. Получатель должен допускать новые необязательные поля.

## Проверка подписи

Подпись покрывает точные байты тела до разбора JSON. В заголовке время в **секундах** Unix. Пример на Python с ключом, прочитанным из защищённого хранилища

```python
import hashlib
import hmac
import time

def verify(headers, raw_body, secret):
    delivery = headers["X-EngiCloud-Delivery"]
    timestamp = headers["X-EngiCloud-Timestamp"]
    if not timestamp.isdecimal() or abs(int(timestamp) - time.time()) > 300:
        return False
    signed = f"{timestamp}.{delivery}.".encode("ascii") + raw_body
    expected = "v1=" + hmac.new(secret.encode(), signed, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, headers["X-EngiCloud-Signature"])
```

Проверяйте подпись и допустимый возраст запроса **до** обработки. Атомарно фиксируйте идентификатор доставки вместе с результатом операции. Уже обработанному идентификатору возвращайте 2xx. Если подтверждение потерялось, Core может повторить запрос с тем же идентификатором и новой подписью. Ответ 429 может задавать задержку в секундах через Retry-After. Ошибки соединения, 408 и 5xx допускают повтор. Другие ответы вне 2xx считаются окончательной ошибкой.

Для каждого запроса Core проверяет весь набор DNS-адресов и закрепляет допустимые адреса. Закрыты локальные, частные, зарезервированные, link-local и metadata-адреса, включая IPv6 и IPv4-mapped формы. Переходы по Location, системный HTTP-прокси и URL с учётными данными отключены. Лимит отправляемого JSON равен 64 КиБ. Для результата достаточно заголовков, тело ответа не читается и не сохраняется.
