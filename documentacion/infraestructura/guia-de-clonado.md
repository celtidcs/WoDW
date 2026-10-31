# Guía de clonado y arranque: WoDW

Pensada para alguien que no conoce el proyecto.

1. **Instalar Rust**: https://rustup.rs (canal estable).
2. **Herramientas del sistema**: ver [requisitos.md](requisitos.md). En Linux hacen falta, entre
   otras, `build-essential` (compila el decodificador H.264) y `libasound2-dev` (sonido).
3. **Obtener el código**: `git clone https://github.com/celtidcs/WoDW.git` y entrar en la carpeta.
4. **Preparar el entorno** (instala componentes, compila y ejecuta las pruebas):
   - Windows (PowerShell): `powershell -ExecutionPolicy Bypass -File documentacion/infraestructura/preparar-entorno.ps1`
   - Linux: `bash documentacion/infraestructura/preparar-entorno.sh`
5. **Compilar la versión final**: `cargo build --release`. Salen dos ejecutables en
   `target/release/`: `wodw(.exe)` y `wodw-worker(.exe)`. Tienen que ir juntos en la misma carpeta:
   el primero lanza al segundo para abrir cada página.
6. **Puentes integrados (opcional)**: para usar `puentes_integrados`, crea junto al ejecutable una
   carpeta `transportes/` con `lyrebird` (`lyrebird.exe` en Windows), sacado del Expert Bundle oficial
   de Tor Project (`tor-expert-bundle-*.tar.gz` en https://dist.torproject.org/torbrowser/), después de
   comprobar su firma como explica https://support.torproject.org/tbb/how-to-verify-signature/.
7. **Configurar (opcional)**: copiar `wodw.ejemplo.toml` como `wodw.toml` junto al ejecutable.
8. **Arrancar**: ejecutar el binario. La barra inferior indica cuándo Tor está conectado.
9. **Comprobaciones de calidad** antes de proponer cambios (todas deben terminar sin errores ni avisos):
   ```bash
   cargo test --all-features
   cargo clippy --all-targets --all-features -- -D warnings
   cargo fmt --check
   cargo doc --all-features --no-deps
   cargo audit
   ```
