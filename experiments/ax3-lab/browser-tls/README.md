# HTTPS-клиент для измерений Cloudflare

Один экземпляр WebAssembly обслуживает одно соединение с `speed.cloudflare.com`. Модуль использует rustls с проверкой имени и цепочки сертификатов через webpki-roots. Среда браузера предоставляет часы и криптографический генератор случайных чисел. Весь код загрузки находится в `../rust/src/speed_client.js`.

## Сборка

Готовый `browser_tls.wasm` включён в репозиторий. При обычной сборке панели `../rust/build.rs` упаковывает его вместе с интерфейсом. Для пересборки из этого каталога нужны Rust, цель `wasm32-wasip1`, Clang с поддержкой WebAssembly и llvm-ar. Изменения исходников модуля и его зависимостей нужно сопровождать пересборкой артефакта.

```sh
rustup target add wasm32-wasip1
CC_wasm32_wasip1=clang AR_wasm32_wasip1=llvm-ar cargo build --locked --target wasm32-wasip1 --release
cp target/wasm32-wasip1/release/browser_tls.wasm browser_tls.wasm
```

В проверенной сборке применены Rust 1.100.1, Zig 0.14.1 в режиме C-компилятора для wasm32-wasi и версии библиотек из Cargo.lock. У разных компиляторов хеши могут различаться.

Проверки `test_access.cjs` используют локальный обработчик авторизации и проверяют загрузку WebAssembly, формирование TLS ClientHello, права доступа и запрет запросов без полномочий. `test_speed_channels.cjs` проверяет интерфейс на локальных данных. На стенде ARM64 тест `speed::client::ax3_cloudflare` запускается отдельно и требует явно заданного `UVPNC_LAB_CHECK=client-speed`. Он использует до трёх уже включённых каналов и передаёт тестовые данные в Cloudflare.
