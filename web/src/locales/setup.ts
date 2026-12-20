export const setup = {
  ms: 'мс',
  'Test unconfirmed recovery': 'Проверить сбой восстановления',
  'Failed step': 'Ошибка на этапе',
  'Automatic access recovery is unconfirmed': 'Автоматическое восстановление доступа не подтверждено',
  'Check SSH, UFW and the rollback service log there. Keep the recovery snapshot until you have verified access.':
    'Проверьте в консоли SSH, UFW и журнал службы отката. Сохраните снимок восстановления до проверки доступа.',
  'A reboot is required. Schedule it after verifying access. EngiCloud will not restart the server.':
    'Требуется перезагрузка. Запланируйте её после проверки доступа. EngiCloud не перезагрузит сервер автоматически.',
  'Core checks several valid agent reports before completing setup.':
    'Для завершения настройки Core должен получить несколько корректных отчётов агента.',
  'First confirm access through the provider console. Verify the host fingerprint, sign in and review a new plan.':
    'Сначала проверьте доступ через консоль провайдера. Сверьте отпечаток SSH, выполните вход и проверьте новый план.',
  'Verify the host fingerprint and sign in again. Core will inspect the server before you approve a new plan.':
    'Сверьте отпечаток SSH и войдите повторно. Core проверит сервер перед подтверждением нового плана.',
  'Compare the host fingerprint in the provider console, confirm SSH and sudo access, then request a new plan.':
    'Сверьте отпечаток в консоли провайдера. Проверьте доступ по SSH и права sudo, затем запросите новый план.',
  'Check disk space, Ubuntu mirrors and the APT log. Wait for pending package operations to finish. Leave lock files in place.':
    'Проверьте место на диске, зеркала Ubuntu и журнал APT. Дождитесь окончания установки пакетов. Сохраните файлы блокировок.',
  'Check the Docker repository, the Docker service log and the Compose plugin. Keep existing containers and data.':
    'Проверьте репозиторий Docker, журнал службы Docker и плагин Compose. Сохраните существующие контейнеры и данные.',
  'Check UFW rules for both IPv4 and IPv6, the SSH port and any Docker forwarding rules.':
    'Проверьте правила UFW для IPv4 и IPv6, порт SSH и правила пересылки Docker.',
  'Validate the OpenSSH configuration in the provider console and verify key access for a separate administrator.':
    'Проверьте конфигурацию OpenSSH в консоли провайдера и вход по ключу для отдельной учётной записи администратора.',
  'Check a second SSH login, the host fingerprint and sudo privileges before closing the original session.':
    'До закрытия исходной сессии проверьте вход по SSH во второй сессии, отпечаток хоста и права sudo.',
  'Check the engicloud-agent service and outbound HTTPS. Keep any existing server record and its key.':
    'Проверьте службу engicloud-agent и исходящие соединения HTTPS. Сохраните существующую карточку сервера и ключ агента.',
  'Check the final configuration and recent reports from this agent in Core. Keep the server record and its history.':
    'Сверьте итоговую конфигурацию и последние отчёты агента в Core. Сохраните карточку сервера и историю.',

  'Saved rules may block this SSH connection when UFW starts. Merging is unavailable.':
    'После включения UFW сохранённые правила могут заблокировать текущий вход по SSH. Объединение недоступно.',
  'Conflicts with the profile': 'Конфликт с профилем',
  'Merge keeps omitted ports open. To remove permissions, choose Replace.':
    'Объединение сохранит доступ к исключённым портам. Чтобы удалить разрешения, выберите «Заменить».',
  Preserve: 'Сохранить',
  Merge: 'Объединить',
  Replace: 'Заменить',
  'Firewall rules': 'Правила сетевого экрана',
  'Keep the current firewall and skip the rules from this profile.':
    'Оставить сетевой экран как есть. Правила из профиля применяться не будут.',
  'Keep existing rules and add compatible permissions. SSH restrictions stay in place.':
    'Добавить только совместимые разрешения. Существующие правила и ограничения SSH сохранятся.',
  'Replace all UFW user rules with SSH and the ports in this plan. This includes outbound and routed rules.':
    'Удалить все пользовательские правила UFW, включая исходящие и правила пересылки. Останутся SSH и порты из плана.',
  'UFW is already active and is managed outside EngiCloud.':
    'UFW уже включён. Его правила настроены вне EngiCloud.',
  'UFW is off, but saved rules will take effect when it starts.':
    'UFW выключен. Сохранённые правила вступят в силу при включении.',
  'UFW settings have changed since the last setup.':
    'Настройки UFW изменились после последней настройки через панель.',
  'The default UFW policies differ from this profile. Merging is unavailable.':
    'Политики UFW по умолчанию отличаются от профиля. Объединение недоступно.',
  'The current SSH port differs from the saved port.': 'Текущий порт SSH отличается от сохранённого.',
  'The Docker firewall hook is missing or has changed.':
    'Отсутствует или изменён обработчик правил Docker.',
  'Active kernel rules do not match the saved policy.':
    'Действующие правила ядра отличаются от сохранённых настроек.',
  'The firewalld service is active.': 'На сервере работает firewalld.',
  'The nftables service is active.': 'На сервере работает служба nftables.',
  'Additional nftables tables were detected.': 'Обнаружены дополнительные таблицы nftables.',
  'IPv6 filtering is disabled in UFW.': 'Фильтрация IPv6 выключена в UFW.',
  'The INPUT chain has rules outside UFW or a custom default policy.':
    'В цепочке INPUT есть правила вне UFW или изменена политика по умолчанию.',
  'Custom UFW files or unsupported rules prevent automatic changes.':
    'Автоматическое изменение заблокировано из-за нестандартных файлов или правил UFW.',
  'Only part of the rule list could be read. Automatic changes are blocked.':
    'Получена только часть правил. Автоматическое изменение заблокировано.',
  'The saved EngiCloud firewall policy cannot be read.':
    'Не удалось прочитать настройки сетевого экрана, сохранённые EngiCloud.',
  'The active IPv4 or IPv6 rules could not be verified.':
    'Не удалось проверить действующие правила IPv4 или IPv6.',
  'Docker already publishes ports outside EngiCloud control.':
    'Docker уже публикует порты, которыми EngiCloud не управляет.',
  'The Docker network configuration is unsupported.':
    'Текущая конфигурация сети Docker не поддерживается.',
  Allow: 'Разрешить',
  Deny: 'Блокировать',
  Reject: 'Отклонить',
  Limit: 'Ограничить',
  Other: 'Другое',
  Incoming: 'Входящие',
  Outgoing: 'Исходящие',
  Forwarded: 'Пересылка',
  'Any port': 'Любой порт',
  'Additional conditions': 'Дополнительные условия',
  'Repeat the SSH check to see the cause and rules.':
    'Повторите проверку SSH, чтобы увидеть причину и список правил.',
  'Why the firewall needs review': 'Причина конфликта',
  'Detected rules': 'Обнаруженные правила',
  'UFW is active': 'UFW включён',
  'The list shows recognized UFW and INPUT rules only.':
    'Показаны только распознанные правила UFW и цепочки INPUT.',
  'Show less': 'Свернуть',
  'No UFW user rules found.': 'Пользовательских правил UFW не найдено.',
  'To keep this firewall, go back and turn off Docker installation.':
    'Чтобы сохранить сетевой экран, вернитесь к профилю и отключите установку Docker.',
  'Existing UFW rules': 'Существующие правила UFW',
  'Permissions from the profile': 'Разрешения из профиля',
  'Existing UFW rules remain. Docker forwarding uses only the permissions in this plan.':
    'Правила UFW сохранятся. Для пересылки Docker используются только разрешения из плана.',
  'I approve replacing UFW rules and allowing SSH from any IP. I have console access.':
    'Подтверждаю замену правил UFW и доступ к SSH с любого IP. У меня есть доступ к консоли сервера.',
  'Choose whether to preserve, merge or replace the rules after the SSH check.':
    'После проверки SSH можно сохранить, объединить или заменить правила.',
  'This configuration cannot be changed safely. Choose Preserve or review the firewall on the server.':
    'Безопасно изменить правила не удалось. Выберите «Сохранить» или проверьте сетевой экран на сервере.',
  'A requested rule overlaps a restriction or changes an existing source. Edit the rule or preserve the current policy.':
    'Правило пересекается с ограничением или меняет разрешённый источник. Измените правило или выберите «Сохранить».',
  'Merging would exceed the rule limit. Reduce the number of rules or choose Preserve.':
    'После объединения правил будет слишком много. Сократите список или выберите «Сохранить».',
  'Keep maintenance mode on after setup': 'Оставить режим обслуживания после настройки',
  'Automatic maintenance pauses alerts during setup and rollback.':
    'На время настройки и отката автоматически включается режим обслуживания. Оповещения приостановлены.',
  'Custom SSH settings detected. Skip SSH restrictions or review the server configuration.':
    'Обнаружены нестандартные настройки SSH. Отключите ограничения в профиле или проверьте конфигурацию сервера.',
  'SSH password sign-in disabled': 'Вход по паролю через SSH отключён',
  'Root SSH sign-in disabled': 'Вход root через SSH отключён',
  'Provider, tags and description': 'Провайдер, теги и описание',
  'Rolled back': 'Отменено',
  'Setup incomplete': 'Настроено частично',
  'Completed changes remain in place. Recheck the server before retrying.':
    'Выполненные изменения могут сохраниться. Перед повтором проверьте сервер.',
  'Last setup failed. Recheck the current firewall over SSH.':
    'Последняя настройка завершилась с ошибкой. Проверьте текущие правила по SSH.',
  'Custom automatic update settings detected. Skip updates or review the Ubuntu repositories.':
    'Обнаружены нестандартные настройки автообновлений. Пропустите обновления или проверьте источники Ubuntu.',
  'Listening ports': 'Порты служб',
  'These services may lose inbound access': 'Эти службы могут стать недоступны извне',
  'I approve restricting access to these ports.': 'Подтверждаю ограничение доступа к этим портам.',
  'The firewall will stay unchanged. Check the exposure of published Docker ports.':
    'Правила сетевого экрана останутся без изменений. Проверьте доступность опубликованных портов Docker извне.',
  'Already installed': 'Уже установлено',
  'Existing agent verified': 'Действующий агент проверен',
  'Only SSH will accept new connections unless you add more ports.':
    'Без дополнительных правил новые входящие подключения разрешены только по SSH.',
  'Review ports and sources. Networks for the same port and protocol must not overlap.':
    'Проверьте порты и источники. Сети для одного порта и протокола не должны пересекаться.',
  'Recheck server and SSH access': 'Проверить сервер и доступ по SSH',
  'Install Ubuntu security updates': 'Установить обновления безопасности Ubuntu',
  'Install Docker Engine and Compose': 'Установить Docker Engine и Compose',
  'Apply inbound rules with rollback': 'Применить входящие правила с автооткатом',
  'Restrict SSH sign-in': 'Ограничить способы входа по SSH',
  'Verify a new SSH connection': 'Проверить новое SSH-соединение',
  'Connect EngiCloud Agent': 'Подключить EngiCloud Agent',
  'Verify the result and monitoring': 'Проверить результат и мониторинг',
  'The SSH worker is unavailable. Monitoring is still available.':
    'Исполнитель SSH недоступен. Мониторинг продолжает работать.',
  'Check the IP address, user, ports and source networks.':
    'Проверьте IP-адрес, пользователя, порты и сети источников.',
  'Another operation is in progress. Try again shortly.':
    'Уже выполняется другая операция. Повторите через некоторое время.',
  'Check your dashboard password.': 'Проверьте пароль от панели.',
  'The check expired. Verify the host again.': 'Срок проверки истёк. Проверьте сервер заново.',
  'Could not connect. Check the SSH port and provider firewall.':
    'Нет подключения. Проверьте SSH-порт и сетевой экран провайдера.',
  'The SSH host key changed. Stop and verify it with your provider.':
    'Ключ SSH изменился. Сверьте отпечаток с провайдером.',
  'SSH sign-in failed. Check the user and sign-in method.':
    'Не удалось войти по SSH. Проверьте пользователя и способ входа.',
  'Use a dedicated unencrypted Ed25519 or RSA key.':
    'Используйте отдельный ключ Ed25519 или RSA без парольной фразы.',
  'Administrator access is required. Check sudo and Python 3.':
    'Нужны права администратора. Проверьте sudo и Python 3.',
  'Requires Ubuntu Server 22.04 or 24.04 LTS, systemd and Python 3.':
    'Нужна Ubuntu Server 22.04 или 24.04 LTS с systemd и Python 3.',
  'Insufficient free space on the server.': 'На сервере недостаточно свободного места.',
  'Existing packages or Docker settings conflict. Skip Docker or resolve them first.':
    'Конфликт пакетов или настроек Docker. Пропустите установку Docker или устраните конфликт.',
  'SSH is already protected. Remove its port from the additional rules.':
    'Порт SSH защищён автоматически. Удалите его из дополнительных правил.',
  'Existing Docker networking needs review. Firewall changes are blocked.':
    'Сеть Docker требует проверки. Изменение правил заблокировано.',
  'Existing firewall rules need review. EngiCloud will preserve them.':
    'Уже настроены сторонние правила. EngiCloud сохранит их без изменений.',
  'The agent does not match this server. Check its installation and server record.':
    'Агент не соответствует серверу. Проверьте установку и карточку ноды.',
  'A server with this name already exists.': 'Сервер с таким названием уже существует.',
  'The server changed after inspection. Review a new plan.':
    'Параметры сервера изменились после проверки. Просмотрите новый план.',
  'The operation timed out. Recheck the server before retrying.':
    'Истекло время ожидания. Перед повтором проверьте состояние сервера.',
  'Setup was interrupted. Recheck the server before continuing.':
    'Подготовка прервалась. Проверьте сервер перед продолжением.',
  'Package update failed. Check the Ubuntu repositories and APT status.':
    'Ошибка обновления пакетов. Проверьте репозитории Ubuntu и состояние APT.',
  'Docker installation or verification failed. Check the official repository.':
    'Не удалось установить или проверить Docker. Проверьте официальный репозиторий.',
  'Could not verify the firewall policy.': 'Не удалось подтвердить правила сетевого экрана.',
  'Could not verify administrator access.': 'Не удалось подтвердить доступ администратора.',
  'Previous access rules restored. Installed packages remain on the server.':
    'Прежние правила доступа восстановлены. Установленные пакеты остались на сервере.',
  'Access could not be confirmed. Check the provider console before retrying.':
    'Доступ не подтверждён. Перед повтором проверьте консоль хостинга.',
  'Agent verification failed. Check the service and outbound HTTPS.':
    'Агент не прошёл проверку. Проверьте службу и исходящий HTTPS.',
  'Could not complete the request. Check setup history before retrying.':
    'Не удалось завершить запрос. Сверьтесь с историей подготовки перед повтором.',
  'Monitoring only': 'Только мониторинг',
  'Set up via SSH': 'Настроить по SSH',
  'Access rules': 'Правила доступа',
  Configuration: 'Настройка',
  Access: 'Доступ',
  Review: 'План',
  'Get SSH fingerprint': 'Получить отпечаток SSH',
  'Check server': 'Проверить сервер',
  'Apply plan': 'Начать настройку',
  'Demo only. No connection, installation or credentials.':
    'Деморежим. Подключение и установка имитируются. Данные доступа не нужны.',
  'SSH connection': 'Подключение по SSH',
  'Ubuntu Server 22.04 or 24.04 LTS · x86-64 or ARM64':
    'Ubuntu Server 22.04 или 24.04 LTS · x86-64 или ARM64',
  'Public IP address': 'Публичный IP-адрес',
  'Test rollback': 'Проверка отката',
  'SSH port': 'Порт SSH',
  'SSH user': 'Пользователь SSH',
  'SSH key': 'SSH-ключ',
  Authentication: 'Способ входа',
  'Confirm your EngiCloud password': 'Подтвердите пароль от панели EngiCloud',
  'SSH host fingerprint': 'Отпечаток ключа сервера',
  'Confirm demo fingerprint': 'Подтверждаю тестовый отпечаток',
  'I verified the replacement key with my provider.':
    'Я сверил новый ключ сервера с данными провайдера.',
  'I verified this fingerprint in my provider’s console.':
    'Я сверил этот отпечаток в консоли провайдера.',
  'Private key file': 'Файл приватного ключа',
  'SSH password': 'Пароль SSH',
  'sudo password, if required': 'Пароль sudo, если требуется',
  'The SSH worker uses these credentials in memory for this task only. No changes until approval.':
    'Данные доступа останутся в памяти исполнителя SSH только на время задания. Изменения начнутся после подтверждения.',
  'Use HTTPS to set up servers.': 'Для настройки серверов откройте панель по HTTPS.',
  'Simulate setup': 'Имитировать настройку',
  Standard: 'Стандартный',
  'Save profile': 'Сохранить профиль',
  'Profile name': 'Название профиля',
  'Choose a unique profile name.': 'Укажите уникальное имя профиля.',
  'Profiles exclude sign-in details and SSH restrictions.':
    'Профиль сохраняется без данных для входа и ограничений SSH.',
  'Additional inbound rules': 'Входящие подключения',
  Port: 'Порт',
  Protocol: 'Протокол',
  Source: 'Источник',
  'Any IP or CIDR': 'Любой IP или CIDR',
  'Remove rule': 'Удалить правило',
  'Add rule': 'Добавить правило',
  'The actual SSH port stays open. Leave the source blank for all addresses.':
    'Текущий порт SSH останется открытым. Пустой источник разрешает доступ со всех адресов.',
  'Security updates': 'Обновления безопасности',
  'Install Ubuntu security fixes and enable automatic updates.':
    'Установить исправления Ubuntu и включить автоматические обновления.',
  'Docker Engine and Compose': 'Docker Engine и Compose',
  'Use the official Docker repository and enable startup at boot.':
    'Установить из официального репозитория и включить автозапуск.',
  'UFW and Docker rules': 'Правила UFW и Docker',
  'UFW firewall': 'Сетевой экран UFW',
  'Deny other incoming connections and check Docker port forwarding.':
    'Запретить остальные входящие подключения и проверить пересылку портов Docker.',
  'Disable password sign-in': 'Отключить вход по паролю',
  'Keep SSH key access and disable keyboard-interactive login.':
    'Сохранить доступ по ключу и отключить интерактивную аутентификацию.',
  'Disable root SSH sign-in': 'Запретить вход root по SSH',
  'Require a separate administrator with sudo access.':
    'Вход через отдельного администратора с правами sudo.',
  'To restrict SSH sign-in, use a non-root administrator with an SSH key.':
    'Чтобы ограничить способы входа по SSH, войдите по ключу от имени администратора с sudo вместо root.',
  'In progress': 'Выполняется',
  'Restoring access': 'Восстанавливаем доступ',
  'Setup complete': 'Сервер настроен',
  'Needs attention': 'Требуется проверка',
  'Any IP': 'Любой IP',
  'Docker Engine': 'Docker Engine',
  'Docker Compose': 'Docker Compose',
  Enabled: 'Включено',
  Disabled: 'Выключено',
  'Automatic updates': 'Автообновления',
  'Docker host ports': 'Порты Docker на хосте',
  'Docker forwarding rules verified': 'Правила пересылки Docker проверены',
  'Docker forwarding is not managed by EngiCloud.': 'EngiCloud не управляет пересылкой портов Docker.',
  'Reboot recommended. The server will stay online.':
    'Рекомендуется перезагрузка. Автоматической перезагрузки не будет.',
  'Planned changes': 'План изменений',
  'Allowed inbound ports': 'Разрешённые входящие порты',
  'If the new SSH connection fails, the server restores the previous access rules.':
    'Если новое SSH-подключение не пройдёт проверку, сервер восстановит предыдущие правила доступа.',
  'Rules to remove': 'Будут удалены правила',
  'I approve removing these rules.': 'Подтверждаю удаление этих правил.',
  'I have independent console access and approve SSH restrictions.':
    'У меня есть доступ к консоли провайдера. Подтверждаю ограничения SSH.',
  'The plan is valid for 3 minutes. You can close the panel after starting.':
    'План действует 3 минуты. После запуска панель можно закрыть.',
  'Rollback deadline': 'Время автоотката',
  'Setup report': 'Отчёт о настройке',
  'Could not load setup history.': 'Не удалось загрузить историю подготовки.',
  'Recheck and retry': 'Проверить и повторить',
  'Server setup': 'Подготовка сервера',
  'Setup history': 'История настройки',
  Collapse: 'Свернуть',
  'Show all': 'Показать все',
  'Manage UFW': 'Настроить UFW',
  'Last verified': 'Последняя проверка',
  'UFW is inactive.': 'UFW выключен.',
  'Connect over SSH to inspect and configure inbound access.':
    'Подключитесь по SSH для проверки и настройки входящих подключений.',
} as const
