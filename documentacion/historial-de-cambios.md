# Historial de cambios: WoDW (Waves on Dark Web)

## Versión 0.4.0

Esta versión actualiza la base de seguridad y Tor de WoDW, retira todos los parches locales temporales y consolida el decodificado de audio y vídeo con las versiones `0.3.0` de nuestras bibliotecas en Rust puro.

### Tor más reciente y menos superficie de ataque

- **Arti 0.49 sin parches locales:** la corrección del bloqueo al arrancar Tor en Windows ya forma parte de la distribución oficial (`saturating-time` 0.6.0), por lo que se retira el parche temporal de versiones anteriores.
- **Actualización de seguridad de dependencias:** se corrigen los avisos de seguridad en el análisis de JSON (`serde_json`), direcciones (`url`), base de datos embebida (`rusqlite`/SQLite), criptografía de curvas (`curve25519-dalek`) y llamadas del sistema en Linux (`rustix`), además de sustituir paquetes retirados en crates.io (`serde` 1.0.230 y transitivas).
- **Aviso de nueva versión unificado sobre Tor:** la comprobación de nuevas versiones de WoDW en GitHub se apoya ahora en la biblioteca común `aviso-version-github`, manteniendo intacto el aislamiento de anonimato: la consulta viaja siempre por un circuito Tor dedicado y nunca sale a internet fuera de Tor.

### Audio y vídeo en Rust puro mejorados

- **Opus (`copus_decoder` 0.3.0):** mayor fidelidad frente a `libopus` 1.6.1, recorte suave en coma flotante, ocultación de pérdidas y dimensionado dinámico del búfer.
- **Vídeo H.264 (`crust-h264-video-decoder` 0.3.0):** sustituye a la copia anterior con soporte completo de formatos de croma, profundidades de 8 y 10 bits y decodificación más robusta en Rust sin `unsafe`.

### Mejor experiencia en Linux e inspección sin ventana

- **Arranque claro en Linux:** si faltan bibliotecas gráficas de X11/XKB (`libxkbcommon-x11-0`, `libxcb-xkb1` o `libxcursor1`), WoDW muestra un mensaje claro indicando qué instalar en lugar de cerrarse con un error interno.
- **Modo de inspección sin ventana:** añadido `--inspeccion --carpeta <ruta>` para probar y auditar la interfaz gráfica de forma confinada, sin abrir ventana ni conectarse a la red.

## Versión 0.3.0

Esta versión va de no dejar rastro y de ponérselo más difícil a quien quiera atacarte. Es la más
grande hasta ahora, y casi todo viene activado de serie: no hace falta tocar `wodw.toml` para
tenerlo.

### Nada sale de la carpeta de WoDW

WoDW es ahora portable de fábrica. Todo lo que escribe se queda junto al ejecutable: los datos de
Tor, el registro de la sesión y los canarios. Puedes llevarlo en una memoria USB y, al quitarla, no
queda nada tuyo en el equipo. Las rutas relativas de `wodw.toml` se toman desde esa carpeta, la
abras desde donde la abras.

Tor ya no guarda en el disco qué nodos de entrada eligió, el directorio de la red ni los tiempos de
los circuitos, porque eso delataba que habías usado Tor. Con `[tor] sin_rastro = true`, que viene así
de serie, van a una carpeta junto al ejecutable que se borra al cerrar; si WoDW se cierra de golpe,
la borra el siguiente arranque. El precio es que Tor elige nodos de entrada nuevos en cada sesión. Si
prefieres conservarlos, con `sin_rastro = false` se guardan en la carpeta `datos-tor/`, también junto
al ejecutable.

En Linux, WoDW desactiva además las cachés de sombreadores del controlador gráfico, que dejaban
copias en tu carpeta personal. Hay tres cosas que un programa no puede llevar a su carpeta: el perfil
de la caja de arena de Windows, las huellas que el propio sistema deja de todo programa que se
ejecuta y las cachés gráficas de Windows. Están explicadas en los
[defectos conocidos](defectos-conocidos.md).

### La memoria de WoDW no acaba en el disco

Cuando falta memoria, el sistema puede pasar al disco partes de la memoria de los programas, y en
WoDW esa memoria es lo que muestran las páginas. Ahora WoDW la bloquea para que no pueda acabar ahí
(`[seguridad] bloquear_memoria = true`). En Windows ocupa algo más de memoria, sin que se note en la
velocidad; si se llega al tope de `tope_memoria_bloqueada_mib` (2048 de serie), el registro lo
anota. En Linux solo funciona si el límite `ulimit -l` es ilimitado; si no, el registro te lo dice y
te explica cómo subirlo.

El bloqueo no protege de la hibernación, que escribe toda la memoria en el disco. Por eso, al
arrancar, WoDW comprueba si tu equipo puede hibernar y, si puede o no lo sabe, te lo dice una vez en
el registro con la orden para desactivarla.

### Ventana invisible a las capturas y portapapeles que se vacía solo

En Windows, la ventana de WoDW sale en negro o no sale en las capturas de pantalla y en los
grabadores de escritorio (`[seguridad] anti_captura = true`). No protege de una cámara que apunte a
la pantalla ni de alguien con permisos de administrador. Tampoco podrás hacer tú capturas de WoDW
mientras esté activada; si las necesitas, pon `anti_captura = false`. En Linux WoDW no puede
hacerlo, y el registro lo avisa.

Lo que copias desde WoDW se borra del portapapeles a los 15 segundos
(`[seguridad] segundos_portapapeles`; con `0` no se borra). Solo se borra si sigue siendo lo que
copiaste en WoDW: si entretanto has copiado otra cosa, no se toca. También se vacía en el acto con el
botón del pánico, al cerrar y cuando se borra todo por inactividad. Funciona en Windows y en Linux
con X11. Con Wayland no está comprobado, y un gestor de portapapeles del escritorio puede guardar su
propia copia en el historial.

### Más difícil de atacar

- **Direcciones gemelas.** Una dirección onion que empieza o acaba igual que la de un buscador o un
  acceso verificado, sin ser ella, ya no se abre sin más: la pestaña te avisa, te enseña las dos y te
  ofrece la buena. Abrir la otra exige un botón aparte. Es el truco habitual de las páginas falsas.
  Los cuatro caracteres por cada extremo que bastan para avisar se cambian en `[seguridad]`.
- **Lista blanca en Linux.** El proceso aislado que abre las páginas solo puede hacer las llamadas
  al sistema que necesita, y ya no puede pedir memoria ejecutable; cualquier otra cosa lo mata en el
  acto. Así, un fallo en un decodificador no puede acabar ejecutando código inyectado.
- **Vídeo H.264 en Rust.** El decodificador de H.264 en C se sustituye por uno escrito en Rust, sin
  código inseguro. De paso se arreglan los fallos de imagen de los vídeos con fotogramas B, y un
  vídeo no puede obligar a reservar más memoria de la que declara.
- **Audio Opus sin escrituras.** El decodificador Opus que se usaba intentaba escribir registros de
  depuración en una ruta fija de su autor. Donde esa carpeta no existe no escribía nada, y la caja de
  arena se lo impedía igualmente, pero un decodificador no tiene por qué tocar el disco. WoDW usa
  ahora una versión corregida que, además, decodifica más cerca de la referencia de Opus (libopus)
  cuando se pierden o llegan dañados paquetes y al cambiar de modo.
- **Pruebas de entradas maliciosas.** Todo lo que llega de la red (páginas, imágenes, audio, vídeo,
  respuestas comprimidas) se somete a miles de entradas corruptas o truncadas para comprobar que
  ninguna hace caer el programa.
- **Dependencias al día.** Se actualizan las bibliotecas que tenían avisos de seguridad publicados,
  entre ellas la compresión zstd que usa Tor y `tokio`.

### Más parecido a Tor Browser al conectar

- Hasta ahora cada pestaña tenía sus circuitos; ahora los tiene cada sitio dentro de cada pestaña,
  como en Tor Browser, así que no se puede relacionar por el circuito lo que haces en un sitio con
  lo que haces en otro.
- Las peticiones llevan las mismas cabeceras que Tor Browser 16.0, en el mismo orden y con los
  mismos valores, y WoDW entiende las respuestas comprimidas con gzip, deflate, brotli y zstd.
- Ya no tienes que conseguir tus propios puentes: WoDW trae de serie los puentes obfs4 y Snowflake
  oficiales de Tor Project y el programa que los hace funcionar (`[tor] puentes_integrados`), para
  ocultar a tu proveedor de internet que usas Tor.
- **Puentes automáticos.** Si no has elegido puentes y la conexión directa no llega en un minuto
  (`[tor] segundos_por_intento`), WoDW prueba solo con Snowflake y después con obfs4, sin reiniciar.
  La barra de estado dice qué está probando y, si nada funciona, qué ha probado y por qué falló cada
  intento. Se desactiva con `[tor] puentes_automaticos = false`.
- Con obfs4, Tor se declaraba listo un poco antes de poder abrir circuitos hacia servicios .onion y
  las primeras páginas fallaban. Ahora, durante el primer minuto tras conectar, una página que falla
  por eso se reintenta una vez sola a los 10 segundos (`[red] ventana_reintento_tras_arranque_ms` y
  `pausa_reintento_ms`; con `0` en la ventana no se reintenta).

### Descargas que puedes comprobar

Las publicaciones vienen firmadas: `SHA256SUMS.txt` trae la huella de cada archivo y
`SHA256SUMS.txt.sig` es su firma, con una clave cuya parte pública está en `firma/`. El README explica
cómo comprobarlo. Además, las compilaciones son reproducibles: con el mismo código y el mismo
compilador, cualquiera puede obtener ejecutables idénticos byte a byte a los publicados (ver
`documentacion/infraestructura/reproducibilidad.md`).

En Linux hacen falta también las bibliotecas de ventana `libxcursor1`, `libxkbcommon-x11-0` y
`libxcb-xkb1`, que en un escritorio suelen venir ya instaladas (ver el README).

## Versión 0.2.1

Esta versión arregla tres fallos de la 0.2.0 y amplía la búsqueda. Trae un cambio en la descarga
de Windows: ahora es un `.zip` con dos ejecutables, `wodw.exe` y `wodw-worker.exe`, que tienen que ir
juntos en la misma carpeta.

El más importante afectaba al proceso aislado que abre cada página. Era el mismo ejecutable que la
interfaz y cargaba las bibliotecas gráficas de Windows, así que tenía acceso a tu escritorio, y en
otros escritorios (algunos entornos remotos o automatizados) ni siquiera arrancaba. Ahora es un
ejecutable propio, sin nada de interfaz, que funciona en cualquier escritorio y está cortado del
núcleo gráfico de Windows, una de las partes del sistema más atacadas.

El primero afectaba a Torch: la dirección que traía WoDW estaba mal escrita y nunca llegó a
funcionar. Toda dirección `.onion` moderna lleva dentro una suma de control que delata los errores
de copia, y WoDW no la comprobaba. Ahora sí lo hace, tanto en los buscadores que trae como en los
que añadas tú, así que una dirección mal escrita se rechaza al arrancar en lugar de fallar en
silencio.

El segundo, que en Windows se abría una ventana de terminal junto a la de WoDW. Además de sobrar,
mostraba mensajes técnicos a la vista, y si la cerrabas, WoDW se cerraba de golpe sin su limpieza
normal. Ya no aparece; si WoDW no puede arrancar, por ejemplo por un error en `wodw.toml`, te lo
explica en una ventana de aviso.

En cuanto a la búsqueda, cada buscador indica ahora su fiabilidad. «Verificado» significa que una
fuente oficial del propio sitio confirma su dirección y que se ha abierto por Tor desde WoDW; «sin
verificar», que no hay tal confirmación. De serie vienen Ahmia, DuckDuckGo Onion, OnionLand y VormWeb,
verificados, y Tor66, sin verificar y marcado con ⚠. Torch, Haystak y Phobos ya no vienen: la red Tor
no tiene publicado su servicio, señal de que están apagados o abandonados.

También hay un botón nuevo, «Accesos», con sitios que se abren de un clic: los directorios
antiphishing dark.fail y tor.taxi, que dicen qué sitios están en línea y cuáles son sus direcciones
auténticas (ojo: también listan mercados ilegales), y la web del Tor Project. Puedes añadir los tuyos
en `wodw.toml`.

## Versión 0.2.0

Esta versión trae una corrección de seguridad importante, así que conviene actualizar cuanto antes.
En la 0.1.0, cuando se pulsaba el botón del pánico en Windows, el propio sistema guardaba en
`%LOCALAPPDATA%\CrashDumps` una copia de la memoria de WoDW, con lo que hubiera en pantalla en ese
momento, y además un informe de error. Era justo lo contrario de lo que debe hacer un botón pensado
para no dejar rastro. La 0.2.0 cierra la aplicación en unas décimas de segundo sin que Windows
llegue a escribir nada. Si usaste el pánico con la versión anterior, borra los archivos
`wodw.exe.*.dmp` de esa carpeta; en los [defectos conocidos](defectos-conocidos.md) se explica con
más detalle.

### WoDW ya muestra audio y vídeo

Hasta ahora WoDW solo enseñaba texto e imágenes. A partir de esta versión también reproduce audio
(MP3, OGG, Opus, FLAC, WAV y AAC) y vídeo (MP4 con H.264 y WebM con AV1, hasta 4K). Ninguno de los
dos se reproduce tal como llega. El sonido se reconstruye siempre a 48 kHz, se le quitan los
ultrasonidos, que podrían servir para rastrear dispositivos, y pasa por un limitador que impide
picos de volumen dañinos. Del vídeo se vuelve a dibujar cada fotograma a partir de sus píxeles, de
modo que del archivo original no sale nada más: ni metadatos, ni subtítulos, ni pistas ocultas.

Nada suena ni se descarga por su cuenta. Las imágenes, audios y vídeos de una página aparecen en
una lista y solo se abren cuando los pulsas, y el audio y el vídeo esperan a que pulses
«Reproducir». Hay botones para pausar, parar y ajustar el volumen.

Las imágenes admiten ahora también TIFF, ICO, QOI y AVIF. Como antes, se rehacen píxel a píxel y
pierden todos sus metadatos. El límite es 4K, y el tamaño se comprueba antes de abrir el archivo,
no después.

### Más difícil de atacar

El proceso aislado que abre cada archivo ya no puede conectarse a internet en Windows. Ahora se
ejecuta dentro de un AppContainer, una jaula del propio Windows sin permisos, de modo que, aunque
un archivo malicioso lograra engañar al decodificador, no podría comunicarse con nadie saltándose
Tor. En Linux ese corte ya existía. En ambos sistemas el proceso tiene además un tope de memoria.

Cada archivo se identifica por su contenido, sin hacer caso del tipo que anuncia el servidor, y su
estructura interna se revisa antes de entregárselo a ningún decodificador. Los formatos admitidos
forman una lista cerrada: lo que no está en ella no se abre.

### Texto más limpio y en más idiomas

El texto de las páginas pierde los caracteres invisibles, que pueden esconder mensajes o engañar a
la vista, y se normaliza para que dos palabras que parecen iguales lo sean de verdad. Si un enlace
dice llevar a un sitio y en realidad lleva a otro, o usa un nombre disfrazado con caracteres de
otros alfabetos, WoDW lo avisa. Las entidades HTML habituales se muestran ya como su carácter.

WoDW incluye ahora fuentes para cirílico, griego, vietnamita, árabe, persa, chino, japonés, coreano,
georgiano y jemer. En árabe, persa y jemer las letras se ven, pero todavía sueltas, sin unirse como
lo haría un navegador corriente.

### Otras novedades

Puedes activar un registro de la sesión para revisar después qué ha pasado. Tú decides si apunta
solo los sucesos de seguridad o todo, direcciones incluidas, y si se guarda solo al cerrar o
únicamente cuando lo pides. Cada opción explica para qué sirve y qué consecuencias tiene, y las más
reveladoras piden confirmación.

Al abrirse, WoDW comprueba a través de Tor si hay una versión nueva en GitHub y, si la hay, te
avisa. Nunca descarga ni instala nada por su cuenta.

También hay arreglos menores en la interfaz: la ventana ya no puede encogerse hasta esconder la
barra de direcciones, y los errores de conexión de Tor se explican en español.

Si subes la resolución máxima en `wodw.toml`, WoDW comprueba ahora al arrancar que el canal con el
proceso aislado tenga sitio para un fotograma de ese tamaño, en lugar de suponer siempre 4K.

Por dentro, el código se ha reorganizado en piezas más pequeñas, cada una con una sola tarea, y las
cifras sueltas se han sustituido por constantes con nombre. El comportamiento no cambia: se ha
comprobado que el resultado de procesar cada archivo de prueba es idéntico byte a byte.

Para compilar en Linux hace falta ahora también `libasound2-dev`, la biblioteca de sonido.

## Versión 0.1.0

Primera versión publicada.

### Navegación
- Navegador de solo lectura sobre Tor con Tor incluido (`arti-client` 0.47): sin JavaScript, sin
  WebView y sin instalar nada más.
- Pestañas con circuitos de Tor separados, Vanguards-Lite, puentes obfs4/Snowflake y HTTPS sobre Tor.
- Búsqueda con Ahmia, Torch y DuckDuckGo Onion; se pueden añadir otros motores.

### Seguridad
- Cada página, imagen o audio se procesa en un proceso aparte, encerrado y de usar y tirar.
  Windows: mitigaciones de proceso, integridad baja y Job Object. Linux: `prctl`, Landlock y
  seccomp, incluido el bloqueo de creación de procesos.
- Cliente HTTP desconfiado: plazos, límites y rechazo de respuestas ambiguas o inyectadas.
- Imágenes reconstruidas a píxeles sin metadatos y con límites contra bombas de descompresión;
  audio con filtro contra ultrasonidos.
- Defensa automática: bloqueo de sitios hostiles, cambio de circuitos, borrado de pestañas, pánico
  automático ante compromiso, borrado por inactividad y al cerrar.
- Botón del pánico con viñeta explicativa y atajo `Esc` ×3.
- Señuelos en disco (opcionales) y en memoria.

### Interfaz y configuración
- Interfaz nativa con `egui`, letterboxing e icono propio.
- Toda la configuración en `wodw.toml`, con `wodw.ejemplo.toml` comentado.

### Conocido
- En Windows se usa temporalmente una copia corregida de la dependencia `saturating-time` hasta
  que Arti publique la corrección de su arranque en Windows. Detalles en
  [arquitectura.md](arquitectura.md) y [defectos-conocidos.md](defectos-conocidos.md).
