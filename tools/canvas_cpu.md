# CPU-кадр CodeView: pan и zoom

Сохраните нужный ракурс Code Graph в CodeView. Из корня репозитория выполните:

```sh
RUN=$(mktemp -d "${TMPDIR:-/tmp}/canvas-cpu.XXXXXX")
DB="$HOME/Library/Application Support/dev.CodeView.CodeView/workspace.sqlite3"
sqlite3 -batch -bail -readonly "$DB" ".backup '$RUN/workspace.sqlite3'"
sqlite3 -batch -bail -readonly "$RUN/workspace.sqlite3" \
  'SELECT json_extract(settings, "$.root.path", "$.mode", "$.camera"),
          json_array_length(settings, "$.expansion.expanded") FROM workspace;'
```

Это резервная копия SQLite, а не копирование открытого файла базы. Runner
берёт из неё путь проекта, камеру и раскрытые папки. Для прогона он создаёт
отдельную копию профиля и отдельный кэш. Храните резервную копию локально:
она содержит настройки и путь проекта.

Когда сборки разрешены:

```sh
RUSTUP_AUTO_INSTALL=0 cargo build --release --locked --offline -p codeview-app --example canvas_cpu
ln target/release/examples/canvas_cpu "$RUN/canvas_cpu"
shasum -a 256 "$RUN/canvas_cpu"
"$RUN/canvas_cpu" "$RUN/workspace.sqlite3" 1440 900 repeat > "$RUN/repeat.log"
"$RUN/canvas_cpu" "$RUN/workspace.sqlite3" 1440 900 continuous > "$RUN/continuous.log"
```

`1440 900` — логический размер тестового canvas. Его можно изменить, но
для A/B он должен совпадать. Используйте тот же backup, исходное рабочее
дерево проекта и Rust toolchain. Не запускайте два замера одновременно.
Сборки используют общий `target`; hardlink сохраняет конкретный бинарник.

- `repeat` (по умолчанию): пары pan ±(24, 12) и зум ±1,25 вокруг центра.
- `continuous`: 64 шага pan (4, 2), 64 обратно, 64 шага плавного зума
  (+0,5), 64 обратно (−0,5). Камера начинает измерение с сохранённой позиции.
- Порядок вкл. → выкл. → выкл. → вкл.; перед каждым проходом 16
  непротоколируемых шагов прогрева. На жест и режим — 128 или 256 замеров
  соответственно. Нет выделения или фильтра Code Files Only; лимит 1024.

Runner проверяет камеру и число узлов на каждом шаге, ноль маршрутов при
выключенных рёбрах и одинаковое число маршрутов на каждом измеренном шаге
двух включённых проходов. Для сравнения двух новых бинарников проверьте
совпадение сигнатур:

```sh
test "$(awk '/camera_nodes_routes=/{n++} END{print n+0}' "$RUN/before-continuous.log")" -eq 4 &&
test "$(awk '/camera_nodes_routes=/{n++} END{print n+0}' "$RUN/after-continuous.log")" -eq 4 &&
diff -u \
  <(awk '/camera_nodes_routes=/{print}' "$RUN/before-continuous.log") \
  <(awk '/camera_nodes_routes=/{print}' "$RUN/after-continuous.log")
```

В Bash или Zsh используйте тот же `diff` для `repeat`. Сигнатура проверяет
биты камеры и числа узлов и маршрутов, не идентичность маршрутов или пикселей.
Старые бинарники из таблицы ниже выпущены до добавления сигнатур: у них
подтверждены камеры внутри ABBA и одинаковые диапазоны числа маршрутов между
сборками, но не поштучное совпадение между сборками.

Замер — время обработки события и автоматической отрисовки CPU-кадра
GPUI `TestPlatform`; он не разделяет подготовку маршрутов и paint.
Второго draw нет. `NoopTextSystem` и reduced motion исключают нативную
типографику и переходы рёбер. Не измеряются открытие проекта, AppKit, GPU,
композитор и FPS дисплея. Runner не включает `cfg(test)` или `paint_probe`
CodeView.

## Release, 2 декабря 2026 года

Apple M1 Pro, `weldability_fortran` (`1c913d8` с локальными изменениями),
720 файлов, 127 раскрытых папок, 0 ошибок сканирования. Камера:
`pan_x=-1103.316650390625`, `pan_y=-2311.42138671875`, `zoom=0.007118108682334423`.
Тестовый canvas 1440 × 900. До — CodeView `17fab7c`; после — первая версия
оптимизации `edge.rs`.

| Траектория / жест | Без рёбер, p50 / p95, до → после (мс) | С рёбрами, p50 / p95, до → после (мс) | Маршруты с рёбрами |
|---|---:|---:|---:|
| Repeat / pan | 1,719 / 2,149 → 1,711 / 2,073 | 45,573 / 47,906 → 34,730 / 42,288 | 727–732 |
| Repeat / zoom | 1,703 / 2,023 → 1,695 / 2,001 | 43,836 / 45,571 → 32,960 / 37,914 | 727 |
| Continuous / pan | 1,573 / 2,028 → 1,604 / 2,342 | 51,402 / 61,368 → 38,651 / 46,314 | 727–803 |
| Continuous / zoom | 1,884 / 2,584 → 1,894 / 2,929 | 44,667 / 53,317 → 34,697 / 46,125 | 531–895 |
