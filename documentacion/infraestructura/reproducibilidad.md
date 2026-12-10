# Compilaciones Reproducibles Byte a Byte en WoDW

Este documento define la arquitectura, configuración y verificación de compilaciones reproducibles (deterministas) para el proyecto WoDW.

## 1. Objetivo

Garantizar que dos compilaciones independientes a partir del mismo árbol de código fuente y la misma versión del compilador de Rust (`rustc`) produzcan artefactos binarios (`wodw.exe`, `wodw-worker.exe` y sus equivalentes ELF en Linux) con exactamente el mismo resumen criptográfico SHA-256 byte a byte, incluso cuando se compilan desde rutas del sistema de archivos totalmente distintas y por usuarios diferentes.

Esto permite:
- **Auditoría independiente:** Cualquier tercero o auditor puede recompilar el código fuente y verificar que el binario distribuido coincide bit a bit con el código auditado.
- **Detección de malware e inyecciones:** Descarta alteraciones furtivas introducidas durante el proceso de empaquetado o en el entorno del desarrollador.
- **Cachés de compilación fiables:** Garantiza que los hashes de los artefactos son deterministas y reproducibles en entornos de integración continua.

## 2. Factores de No-Determinismo y sus Mitigaciones

### 2.1 Marcas de Tiempo PE (`TimeDateStamp`)
En Windows, el enlazador de MSVC (`link.exe`) graba por defecto la fecha y hora de compilación en la cabecera PE (`IMAGE_FILE_HEADER`).
- **Mitigación:** Se pasa la bandera `/Brepro` al enlazador de MSVC (`-C link-arg=/Brepro`). Esto reemplaza la marca de tiempo por un hash criptográfico determinista del contenido del binario.

### 2.2 Cabeceras de Depuración RSDS, Rutas PDB y GUIDs
El enlazador inserta una entrada de depuración en el directorio de depuración PE con un GUID aleatorio de 16 bytes y la ruta absoluta local al archivo de símbolos (`.pdb`).
- **Mitigación:** En compilaciones deterministas se incluye `-C link-arg=/DEBUG:NONE` para eliminar el directorio RSDS de depuración volátil, y `-C link-arg=/PDBALTPATH:%_PDB%` para suprimir rutas absolutas locales del sistema anfitrión.

### 2.3 Rutas Absolutas de Desarrollo y Dependencias
El compilador `rustc` embebe las rutas absolutas de los archivos fuente en mensajes de pánico (`core::panic::Location`), símbolos y diagnósticos. Asimismo, los crates externos descargados en `CARGO_HOME` y los artefactos generados por scripts de construcción (`build.rs`) en el directorio `target` embeben rutas locales del usuario (ej. `C:\Users\nombre\...`).
- **Mitigación:** Se aplican múltiples prefijos `--remap-path-prefix`:
  - `<RUTA_PROYECTO>=/wodw`: normaliza las rutas del código fuente de WoDW.
  - `<CARGO_HOME>=/cargo`: normaliza las rutas de todas las dependencias externas del registro.
  - `<RUSTUP_HOME>=/rustup`: normaliza las rutas del toolchain estándar.
  - `<TARGET_DIR>=/target`: normaliza las salidas intermedias de `build.rs` (`OUT_DIR`).

### 2.4 Espacios en Rutas y Codificación Segura de Argumentos
Las rutas con espacios (ej. carpetas de usuario o unidades compartidas) pueden fragmentarse si se concatenan en cadenas simples de `RUSTFLAGS`.
- **Mitigación:** Se utiliza la variable de entorno estándar `CARGO_ENCODED_RUSTFLAGS` empleando el delimitador ASCII Unit Separator (`0x1F`), tanto en Windows como en Linux, garantizando un paso de argumentos atómico a `cargo` y `rustc`.

### 2.5 Entornos Linux / UNIX
En sistemas Linux con enlazadores GNU `ld` o `lld`:
- Se define `SOURCE_DATE_EPOCH` (ej. `1700000000`).
- Se remapean las rutas del proyecto, dependencias y target con `--remap-path-prefix`.
- Se normaliza el identificador de compilación con `-C link-arg=-Wl,--build-id=none`.

### 2.6 Aislamiento de Código Versionado y Finales de Línea (CRLF/LF)
Para evitar que archivos locales no rastreados o cachés alteren el binario, el procedimiento de doble compilación exporta exclusivamente los archivos versionados mediante `git archive HEAD`.
- **Finales de línea (CRLF/LF):** en Windows, si Git tiene `core.autocrlf = true`, los archivos de texto extraídos al árbol de trabajo pueden convertirse a CRLF, lo que altera las constantes embebidas con `include_str!` / `include_bytes!` y cambia el SHA-256 final del ejecutable respecto a un árbol en LF. Para reproducir los binarios publicados byte a byte, `.gitattributes` fija finales de línea LF y las copias de exportación deben hacerse con `git -c core.autocrlf=false archive`.

## 3. Herramientas Canónicas Versionadas

El proyecto proporciona las siguientes herramientas oficiales en el repositorio público bajo `documentacion/infraestructura/`:

- `documentacion/infraestructura/compilar-reproducible.ps1`: Script de compilación determinista y verificación de doble compilación para Windows.
- `documentacion/infraestructura/compilar-reproducible.sh`: Script de compilación determinista y verificación de doble compilación para Linux/macOS.

### Ejemplo de uso (Windows)
```powershell
# Compilar binarios reproducibles y obtener su SHA-256 en release
powershell -ExecutionPolicy Bypass -File .\documentacion\infraestructura\compilar-reproducible.ps1 -Binario todos -Perfil release

# Realizar doble compilación completa independiente desde dos árboles clonados y verificar identidad byte a byte
powershell -ExecutionPolicy Bypass -File .\documentacion\infraestructura\compilar-reproducible.ps1 -Binario todos -Perfil release -VerificarDobleCompilacion
```

### Ejemplo de uso (Linux)
```bash
# Compilar binarios reproducibles en release
./documentacion/infraestructura/compilar-reproducible.sh todos release

# Realizar doble compilación y verificación
./documentacion/infraestructura/compilar-reproducible.sh todos release "" 2 --verificar-doble-compilacion
```

## 4. Pruebas Barrera de Aceptación

El archivo `tests/barreras_reproducibilidad.rs` contiene las pruebas barrera que verifican mecánicamente:
1. La existencia e integridad de los scripts oficiales versionados en `documentacion/infraestructura/`.
2. La presencia obligatoria de los flags deterministas (`/Brepro`, `/DEBUG:NONE`, `/PDBALTPATH`, `--remap-path-prefix`, `CARGO_ENCODED_RUSTFLAGS`).
3. El remapeo exhaustivo de rutas de dependencias (`CARGO_HOME`, `target`).
4. El control estricto de errores (`throw` / `exit 1`) ante cualquier discrepancia.
5. La exportación limpia de código versionado vía `git archive`.
6. La configuración adecuada para Linux (`SOURCE_DATE_EPOCH`, `--build-id=none`, `CARGO_ENCODED_RUSTFLAGS`).
