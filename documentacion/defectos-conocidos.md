# Defectos conocidos: WoDW (Waves on Dark Web)

Aquí está todo lo que sé que falla o falta. Cada ficha explica qué pasa, qué se ha comprobado, qué
queda por confirmar y cuál sería el siguiente paso. Si encuentras algo que no esté aquí, abre una
[incidencia](https://github.com/celtidcs/WoDW/issues).

| ID | Componente | Gravedad | Estado |
|---|---|---|---|
| D-1 | Worker en Windows | Alta | **Corregido en 0.2.0** |
| D-2 | Worker en Windows | Media | **Corregido en 0.2.1** |
| D-3 | Worker en Linux / Tails | Alta | Corregido en Linux; Tails sin probar |
| D-4 | Dependencias | Media | Aceptado con excepción |
| D-5 | Arranque de Tor en Windows | Alta | **Corregido en 0.4.0** (Arti 0.49 / `saturating-time` 0.6.0 sin parche) |
| D-6 | Botón del pánico (Windows) | Crítica | **Corregido en 0.2.0** |
| D-7 | Texto en árabe, persa y jemer | Baja | Abierto |
| D-8 | Buscador Torch | Media | **Corregido en 0.2.1** |
| D-9 | Consola en Windows | Media | **Corregido en 0.2.1** |
| D-10 | Proceso aislado en Windows | Alta | **Corregido en 0.2.1** |
| D-11 | Vídeo H.264 con fotogramas B | Media | **Corregido en 0.3.0** |
| D-12 | Primeras páginas con puentes obfs4 | Media | **Mitigado en 0.3.0** |
| D-13 | Diferencias de conexión con Tor Browser | Baja | Decisión de diseño |
| D-14 | Rastros fuera de la carpeta de WoDW | Baja | Fuera del alcance de una aplicación |
| D-15 | Vídeo H.264 con POC de tipo 2 | Baja | Abierto (sin fallo observado) |
| D-16 | Bibliotecas de ventana en Linux | Baja | **Corregido en 0.4.0** (comprobación previa con mensaje claro) |

## D-1 — El Worker conserva acceso a la red en Windows

> **Corregido en la 0.2.0**: el Worker se ejecuta en un AppContainer sin permisos y no puede abrir
> conexiones de red (comprobado contra internet real). Lo que sigue describe el problema original.

1. **Qué pasa**: una vez encerrado, el Worker de Windows ya no puede escribir en el perfil del
   usuario ni lanzar procesos, pero todavía puede abrir conexiones de red: la integridad baja no lo
   impide.
2. **Comprobado**: las políticas de mitigación de procesos de Windows no incluyen ninguna de red.
3. **Por confirmar**: AppContainer lo resolvería, pero exige dar permiso de lectura y ejecución al
   grupo «ALL APPLICATION PACKAGES» sobre el propio ejecutable.
4. **Siguiente paso**: lanzar el Worker dentro de un AppContainer sin capacidades. No se ha hecho
   porque implica cambiar los permisos de un archivo del usuario en cada arranque.

## D-2 — `DisallowWin32kSystemCalls` no se puede aplicar

> **Corregido en la 0.2.1**: el proceso aislado es ahora un ejecutable propio, `wodw-worker`, que no
> carga nada gráfico y se encierra sin acceso al núcleo gráfico de Windows. Lo que sigue describe el
> problema original.

1. **Qué pasa**: Windows rechaza esta mitigación (error 19) en el ejecutable real.
2. **Comprobado**: no es un problema de parámetros; la misma llamada funciona en un binario que no
   carga `user32.dll`.
3. **Por confirmar**: que la causa sea que el ejecutable único carga la parte gráfica de Windows.
4. **Siguiente paso**: un ejecutable de Worker separado y sin interfaz. Cambia el empaquetado (dos
   ejecutables) y está pendiente de decidir.

## D-3 — Encierro del Worker en Linux

1. **Qué pasaba**: al probarlo en Linux aparecieron dos fallos. El Worker no llegaba a arrancar,
   porque el filtro seccomp prohibía un `socketpair` local que Tokio necesita, y el encierro no
   impedía crear procesos con `fork`. Una copia del Worker habría podido sobrevivir al borrado de
   emergencia.
2. **Corregido**: se permite solo `socketpair(AF_UNIX)` y se bloquea la creación de procesos sin
   bloquear los hilos. Hay pruebas que fallan si cualquiera de las dos cosas se deshace. Landlock
   funciona en el núcleo probado (Linux 6.6).
3. **Por confirmar**: en núcleos sin Landlock el Worker se niega a procesar, por diseño; podría
   pasar en Tails si su núcleo no lo activa.
4. **Siguiente paso**: probarlo en Tails real.

## D-4 — Avisos de seguridad en dependencias de Arti

1. **Qué pasa**: `cargo audit` señala RUSTSEC-2023-0071 en la biblioteca `rsa`, que llega a través
   de `arti-client`, y avisa de varias bibliotecas indirectas sin mantenimiento (por Arti y por la
   accesibilidad de la interfaz en Linux). Desde la 0.3.0 señala además RUSTSEC-2026-0387 en
   `crypto-bigint` 0.5.5.
2. **Comprobado**: no hay una versión corregida de `rsa`; la excepción está justificada en
   `.cargo/audit.toml`. `crypto-bigint` 0.5.5 figura en `Cargo.lock` solo como dependencia opcional
   de una biblioteca de Arti, y esa opción no está activada: `cargo tree -i crypto-bigint
   --all-features --target all -e all` no la encuentra, así que no llega a los ejecutables. Por eso
   no tiene excepción: el aviso se ve, pero no afecta a WoDW.
3. **Siguiente paso**: actualizar en cuanto Arti cambie esas dependencias.

## D-5 — Tor se quedaba parado en el 15 % en Windows

1. **Qué pasaba**: en Windows, Tor no pasaba del 15 % («descargando el consenso»). En Linux, en el
   mismo equipo y la misma red, arrancaba en 24 segundos.
2. **Comprobado**: no era la red, ni el antivirus, ni el cortafuegos (con Defender desactivado
   pasaba igual, y el Tor clásico oficial arrancaba en 8 segundos en el mismo Windows). La causa es
   un bucle infinito en `saturating-time`, una dependencia de Arti: el reloj de Windows tiene una
   resolución de 100 ns y un cálculo de límites nunca termina. Está reportado en Arti
   ([#2678](https://gitlab.torproject.org/tpo/core/arti/-/issues/2678),
   [#2726](https://gitlab.torproject.org/tpo/core/arti/-/issues/2726)).
3. **Solución temporal**: WoDW compila con una copia corregida de esa dependencia
   (`parches/saturating-time/`). Con ella Tor arranca en Windows en unos 4 segundos.
4. **Siguiente paso**: cuando Arti publique la corrección, actualizar Arti y quitar la copia.

## D-6 — El pánico dejaba un volcado de memoria en el disco (0.1.0)

En la versión 0.1.0, el botón del pánico cerraba WoDW de una manera que Windows interpretaba como un
fallo. El sistema tardaba unos tres segundos y medio en cerrar la aplicación y, mientras tanto,
guardaba en `%LOCALAPPDATA%\CrashDumps` una copia de toda su memoria, de unos 40 MB, con lo que
hubiera en pantalla. También dejaba un informe en
`%ProgramData%\Microsoft\Windows\WER\ReportArchive`.

La versión 0.2.0 lo corrige. El cierre es inmediato, dura unas décimas de segundo y no deja ni
volcados ni informes, tampoco si la aplicación falla o se queda sin memoria. Una prueba automática
lo comprueba en cada compilación.

Si usaste el pánico con la 0.1.0, borra los archivos `wodw.exe.*.dmp` de `%LOCALAPPDATA%\CrashDumps`
y las carpetas `AppCrash_wodw.exe_*` de la carpeta de informes. En el visor de eventos de Windows
quedarán además algunas líneas que dicen que `wodw.exe` se cerró por un error. No contienen nada de
tu sesión, pero sí la hora a la que ocurrió. Para borrarlas hacen falta permisos de administrador.

## D-7 — El árabe, el persa y el jemer se ven con las letras sueltas

En estos alfabetos las letras se unen entre sí y cambian de forma según su posición, y el jemer
además reordena algunos signos. WoDW dibuja cada letra, pero no hace esas uniones, así que el texto
se puede leer con esfuerzo, aunque no se ve como en un navegador corriente.

No es un problema de fuentes: están todas incluidas. La biblioteca con la que se dibuja la interfaz
(`egui`) todavía no sabe componer este tipo de escritura. Arreglarlo exige añadir un motor de
composición de texto, un cambio grande que queda pendiente.

## D-8 — La dirección de Torch estaba mal escrita (0.1.0 y 0.2.0)

La dirección de Torch que traían estas versiones tenía el aspecto de una dirección `.onion` correcta,
pero no superaba la suma de control que llevan dentro todas las direcciones modernas, así que ningún
servicio podía tenerla y la búsqueda con Torch nunca funcionó. WoDW solo comprobaba la longitud y las
letras de la dirección.

La versión 0.2.1 comprueba la suma de control de todas las direcciones `.onion` de buscadores y
accesos directos, y rechaza al arrancar las que no la superan. Torch ya no viene de serie: su
dirección actual no la confirma ninguna fuente oficial y la red Tor no tiene publicado su servicio.

## D-9 — En Windows se abría una terminal junto a la ventana (0.1.0 y 0.2.0)

Junto a la ventana de WoDW aparecía una terminal con mensajes técnicos, entre ellos el nombre del
sitio en cada incidente de seguridad. Si se cerraba, WoDW terminaba de golpe, sin guardar el registro
automático ni borrar el perfil de aislamiento. En la 0.2.1 la terminal ya no aparece, y los errores
que impiden arrancar se muestran en una ventana de aviso.

## D-10 — El proceso aislado dependía del escritorio de Windows (0.2.0)

En la 0.2.0, el proceso aislado que abre cada página era el mismo ejecutable que la interfaz y
cargaba las bibliotecas gráficas de Windows. En el escritorio normal del usuario funcionaba, pero
tenía acceso a ese escritorio, cosa que un proceso aislado no debería tener; y en cualquier otro
escritorio, como los de algunos entornos remotos o automatizados, moría al arrancar (error
`0xc0000142`) y WoDW no podía abrir ninguna página.

Desde la 0.2.1, el proceso aislado es un ejecutable propio, `wodw-worker`, sin nada de interfaz:
funciona en cualquier escritorio, no tiene acceso al del usuario y está cortado del núcleo gráfico
de Windows. Por eso WoDW son ahora dos ejecutables que tienen que ir juntos en la misma carpeta.

## D-11 — Los vídeos H.264 con fotogramas B se veían con fallos (0.2.0 y 0.2.1)

> **Corregido en la 0.3.0**: WoDW decodifica H.264 con una copia corregida de `rusty_h264`, en Rust
> y sin `unsafe` (`parches/rusty_h264-*`), en lugar de OpenH264. Lo que sigue describe el problema
> original.

1. **Qué pasaba**: OpenH264 devolvía imágenes con zonas erróneas en los vídeos con fotogramas B, que
   son la mayoría de los de la web. Los errores se arrastraban de un fotograma al siguiente y
   desaparecían en cada fotograma clave.
2. **Comprobado**: codificando con `ffmpeg -c:v libx264 -bf 3` y comparando fotograma a fotograma
   con FFmpeg, en un 720p real coincidían 16 de 120 fotogramas. Sin fotogramas B salía idéntico. Con
   el decodificador nuevo, esos vídeos salen idénticos a FFmpeg en todos los fotogramas.
3. **No era un fallo de seguridad**: la imagen salía mal, pero el decodificador seguía dentro del
   proceso aislado y no se caía con archivos dañados.

## D-12 — Con puentes obfs4, las primeras páginas podían fallar nada más conectar

> **Mitigado en la 0.3.0** con un reintento automático. La causa dentro de Arti sigue sin comprobar.

1. **Qué pasa**: con `puentes_integrados = "obfs4"` y los datos de Tor ya guardados, Tor se declara
   listo al instante, pero durante unos segundos no consigue abrir circuitos hacia servicios onion:
   las primeras páginas fallan con «Failed to obtain hidden service circuit».
2. **Comprobado**: los mismos puentes funcionan con el Tor oficial en C, así que no es la red. Con
   Snowflake no se ha visto el fallo.
3. **Mitigación**: durante `[red] ventana_reintento_tras_arranque_ms` (60 s) tras el arranque, ese
   error se reintenta una sola vez tras `pausa_reintento_ms` (10 s). Un tiempo agotado no se
   reintenta.
4. **Sin comprobar**: la causa exacta dentro de Arti y cuánto dura exactamente el periodo malo.

## D-13 — Diferencias de conexión con Tor Browser que quedan

> **Decisión de diseño**: WoDW no pretende ser idéntico a Tor Browser, sino otra herramienta, más
> segura. Estas diferencias no se corrigen; se documentan para que sepas que un sitio podría deducir
> que usas WoDW.

1. **Qué pasa**: desde la 0.3.0, las cabeceras de una navegación son idénticas a las de Tor Browser
   16.0, pero WoDW no pide los recursos de la página (hojas de estilo, imágenes, `favicon.ico`),
   que Tor Browser sí pide al abrirla. En `https` usa la biblioteca de cifrado del sistema y
   HTTP/1.1, no la de Firefox y HTTP/2.
2. **Comprobado**: contra una captura real de Tor Browser 16.0 (`tests/datos/LEEME.md`).
3. **Sin comprobar**: si el nivel «Muy seguro» de Tor Browser o su versión de Linux envían
   exactamente las mismas cabeceras.
4. **Por qué no se corrige**: pedir los recursos de la página o imitar el cifrado de Firefox
   añadiría superficie de ataque.

## D-14 — Lo que queda fuera de la carpeta de WoDW y no depende de WoDW

Desde la 0.3.0, WoDW es portable de fábrica: los datos de Tor, el registro y los canarios van junto
al ejecutable. Se ha medido en Linux y en Windows, arrancando WoDW y listando todo lo que se crea
fuera de su carpeta durante la ejecución y después de matar el proceso. Quedan tres cosas que una
aplicación no puede llevar a su carpeta:

1. **Perfil del AppContainer (solo Windows).** El proceso que abre las páginas se ejecuta en un
   AppContainer, la caja de arena del sistema. Para crearlo, Windows registra el perfil
   `WoDW.Worker` en
   `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer` y
   crea su carpeta en `%LOCALAPPDATA%\Packages`. WoDW lo borra al cerrar con normalidad. Si se
   cierra de golpe, el perfil se queda hasta el siguiente cierre normal. Quitar la caja de arena
   para evitarlo restaría seguridad.
2. **Huellas del sistema operativo.** Windows anota que se ha ejecutado un programa (Prefetch,
   UserAssist, Amcache) y guarda una clave de la gestión de ventanas del Explorador; en Linux, la
   terminal guarda su historial. Pasa con cualquier programa.
3. **Cachés de sombreadores del controlador gráfico (solo Windows).** Al dibujar la ventana, el
   controlador de NVIDIA guarda sombreadores compilados en `%LOCALAPPDATA%\NVIDIA\GLCache` (y en
   `AppData\LocalLow\NVIDIA\PerDriverVersion\DXCache`), y Direct3D en `%LOCALAPPDATA%\D3DSCache`.
   En Linux, WoDW las desactiva. En Windows, ni NVIDIA ni Microsoft documentan cómo hacerlo desde un
   programa. Contienen sombreadores, no páginas ni direcciones, pero delatan que se ha ejecutado una
   aplicación OpenGL. No se ha comprobado con controladores de AMD o Intel.

En Windows, la carpeta sin rastro hereda los permisos de la carpeta de WoDW: si otros usuarios del
equipo pueden leer esa carpeta, también podrán leer los datos de Tor mientras dure la sesión. En
Linux se crea con permisos solo para el usuario (`0700`).

## D-16 — En Linux, si faltan unas bibliotecas de ventana, WoDW se cierra sin explicarlo bien

1. **Qué pasa**: WoDW necesita en Linux `libxcursor1`, `libxkbcommon-x11-0` y `libxcb-xkb1`. En
   un escritorio suelen venir ya instaladas, pero en un sistema mínimo pueden faltar. Si falta
   `libxcursor1`, WoDW lo dice con un error al arrancar; si falta `libxkbcommon-x11-0`, se cierra
   con un mensaje técnico (un pánico) que no explica qué hacer.
2. **Qué hacer**: instalarlas, por ejemplo en Debian o Ubuntu con
   `sudo apt install libxcursor1 libxkbcommon-x11-0 libxcb-xkb1`.
3. **Siguiente paso**: en la próxima versión, WoDW lo comprobará al arrancar y lo explicará con un
   mensaje claro.

## D-15 — Vídeos H.264 con POC de tipo 2 y fotogramas desechables, sin probar

1. **Qué pasa**: para `pic_order_cnt_type == 2` (UIT-T H.264 §8.2.1.3), el orden de presentación de
   un fotograma que no sirve de referencia se calcula restando 1. El decodificador lo hace como dice
   la norma, pero la batería de pruebas no tiene ningún flujo con ese caso.
2. **Sin fallo observado**: es un hueco de las pruebas, no un error visto.
3. **Siguiente paso**: un flujo de prueba sintético que lo cubra.
