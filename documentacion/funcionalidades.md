# Funcionalidades de WoDW (Waves on Dark Web)

Este documento describe todo lo que WoDW hace hoy. Lo que todavía no hace está en
[arquitectura.md, Limitaciones conocidas](arquitectura.md#limitaciones-conocidas).

## 1. Conexión y anonimato

WoDW lleva Tor dentro (`arti-client`), así que no hay que instalar nada más ni abrir puertos en el
equipo. Como en Tor Browser, cada sitio tiene sus propios circuitos: dos sitios nunca comparten uno,
ni siquiera visitados desde la misma pestaña, y dos pestañas tampoco. Así un sitio no puede
relacionar por el circuito lo que haces en él con lo que haces en otro. Vanguards-Lite viene
activado de serie para dificultar los ataques que intentan descubrir tu nodo de entrada a Tor.

Ante las webs, WoDW se presenta exactamente igual que Tor Browser 16.0: envía las mismas
cabeceras, en el mismo orden y con los mismos valores, comprobado contra una petición real de Tor
Browser. Para ello acepta, como él, páginas comprimidas (gzip, deflate, brotli y zstd); las
descomprime con decodificadores escritos en Rust y con un tope de tamaño, así que una «bomba» de
compresión se corta antes de ocupar la memoria.

Si no quieres que tu proveedor de internet sepa que usas Tor, WoDW trae puentes de serie: basta con
poner `puentes_integrados = "snowflake"` u `"obfs4"` en `wodw.toml`. Usan `lyrebird`, el programa
oficial de Tor Project, que viene en la carpeta `transportes/`, y las líneas de puente oficiales de
Tor Project. También puedes añadir puentes propios. Y si no has elegido ninguno, no hace falta que
lo pienses: cuando la conexión directa no llega en un minuto, WoDW prueba solo con Snowflake y
después con obfs4, sin reiniciar, y la barra de estado dice en cada momento qué está probando. Si
ninguna vía funciona, el aviso dice qué se ha probado y por qué falló cada una. Si eliges tú los
puentes, WoDW respeta tu elección y espera lo que haga falta. WoDW abre tanto servicios onion v3 como la web normal, siempre a través de
Tor; con `solo_onion = true` se limita a las direcciones `.onion`. Cuando el destino usa HTTPS, la
conexión cifrada va dentro del circuito de Tor.

Los circuitos de todas las pestañas se pueden renovar con un botón del panel defensivo, y la propia
aplicación los renueva cuando detecta una amenaza.

**Sin rastro de Tor en el disco.** Tor necesita guardar datos mientras trabaja: los nodos de entrada
que ha elegido, el directorio de la red y los tiempos de los circuitos. Si se quedaran en la carpeta
del usuario, cualquiera que examinara el equipo sabría que se ha usado Tor. Por eso, de serie, WoDW
los guarda en una carpeta nueva junto a su ejecutable (en Linux, solo accesible para tu usuario) y la
borra al cerrar. Si la aplicación termina de golpe (por el pánico o un corte de luz), esa carpeta la
borra el siguiente arranque, sin tocar la de otra ventana de WoDW que siga abierta. Es un borrado
normal del sistema: en un disco SSD no se puede garantizar que los datos desaparezcan físicamente.
El precio es que Tor elige nodos de entrada nuevos en cada sesión, como en Tails, en lugar de
conservarlos. Con `sin_rastro = false` en `[tor]`, Tor conserva sus datos en la carpeta
`datos-tor/` junto al ejecutable; también se le pueden indicar directorios propios.

**Portable de fábrica.** WoDW no se instala y, sin tocar la configuración, nada de lo que escribe sale
de la carpeta donde está: ni los datos de Tor, ni el registro de la sesión, ni los archivos canario.
En Linux desactiva también la caché de sombreadores del controlador gráfico, que si no se quedaría
en la carpeta del usuario.
Las rutas relativas de `wodw.toml` se toman desde esa carpeta, sea cual sea el directorio desde el
que se lance; una ruta absoluta se respeta, porque es una elección tuya. Hay tres cosas que no dependen
de WoDW: en Windows, el controlador gráfico guarda su caché de sombreadores en la carpeta del
usuario y no hay forma documentada de impedirlo desde un programa; en Windows, la caja de arena del proceso que abre las páginas (AppContainer) obliga al
sistema a registrar un perfil vacío en el registro del usuario y en `%LOCALAPPDATA%\Packages`, que
WoDW borra al cerrar (si se cerró de golpe, lo reutiliza y lo borra la siguiente vez que se cierre
con normalidad); y el propio sistema operativo anota, como con cualquier programa, que se ha
ejecutado (en Windows, Prefetch, UserAssist o Amcache; en Linux, el historial de la terminal). Ver
`defectos-conocidos.md`, D-14.

**La memoria no va al archivo de intercambio.** Cuando falta memoria, el sistema guarda en el disco
(el archivo de paginación de Windows o la zona de intercambio de Linux) partes de la memoria de los
programas, y ahí se quedan aunque el programa se cierre. En WoDW esa memoria es el texto, las
imágenes y los vídeos de las páginas que ves. Por eso, de serie, WoDW bloquea su memoria para que el
sistema no pueda llevarla al disco. En Windows lo hacen la ventana y cada proceso aislado: la
memoria se pide al sistema en bloques que se bloquean al recibirlos, y el mínimo de memoria
residente del programa sube según haga falta hasta un tope (`[seguridad]
tope_memoria_bloqueada_mib`, 2048 MiB). Si se llega al tope, la memoria nueva se usa igualmente
pero sin bloquear, y el registro de la sesión lo anota como incidente; en un proceso aislado, en
cambio, el proceso termina y su página se descarta. En Linux se bloquea todo el proceso, pero solo
si el sistema lo permite sin límite (`ulimit -l` ilimitado): en un Ubuntu normal el límite es de
8 MiB y no se bloquea; el registro lo dice y explica cómo subirlo. Si al arrancar no hay ninguna zona
de intercambio en disco (como en Tails), el aviso es solo informativo. Nada de esto protege de la
**hibernación**, que copia toda la memoria al disco aunque esté bloqueada: si el equipo puede
hibernar (o no se puede comprobar), el registro lo avisa una vez al arrancar y dice cómo
desactivarla (`powercfg /hibernate off` en Windows; `systemctl mask hibernate.target
hybrid-sleep.target suspend-then-hibernate.target` en Linux). Se puede desactivar con `bloquear_memoria = false` en `[seguridad]`.

## 2. Búsqueda y accesos directos

La barra de direcciones acepta una dirección `.onion`, una URL o simplemente palabras. Las palabras
se buscan con el buscador elegido en el desplegable. Cada buscador lleva su **fiabilidad**:
«verificado» quiere decir que una fuente oficial del propio sitio confirma su dirección y que se ha
abierto por Tor desde WoDW; «sin verificar», que ninguna fuente oficial la confirma, así que puede
ser una copia falsa, estar caído o haber cambiado. En el desplegable, los que no están verificados
llevan la marca ⚠ y, si eliges uno, su nombre se ve en ámbar; al pasar el ratón se explica el motivo.
De serie vienen cinco, con Ahmia elegido al arrancar.

Verificados:

**Ahmia:** un buscador curado que filtra activamente el contenido de abusos. Su dirección la
publica su web oficial.

**DuckDuckGo Onion:** la versión HTML, sin JavaScript, del conocido buscador, servida desde su
propio servicio onion. Su dirección la recogen los directorios antiphishing dark.fail y tor.taxi.

**OnionLand:** un buscador de servicios onion con un índice amplio. Su dirección la publica su web
oficial.

**VormWeb:** un buscador de servicios onion con la interfaz en alemán. Su dirección la publica su
web oficial y está firmada por el propio sitio en tor.taxi.

Sin verificar:

**Tor66:** un buscador y directorio de servicios onion. Responde por Tor, pero solo citan su
dirección algunos blogs.

Torch, Haystak y Phobos ya no vienen. Al preparar la versión 0.2.1, la red Tor no tenía publicado
ninguno de los tres, lo que significa que están apagados o abandonados, y ninguna fuente oficial
confirma sus direcciones. Además, la dirección de Torch que traían las versiones 0.1.0 y 0.2.0
estaba mal escrita y nunca funcionó.

El botón **Accesos** abre una lista de sitios que se abren con un clic, cada uno con su fiabilidad y
el motivo. De serie trae **dark.fail** y **tor.taxi**, dos directorios antiphishing que dicen qué
sitios están en línea y publican sus direcciones verificadas (ojo: también listan mercados
ilegales), y la web del **Tor Project**. Los tres están verificados.

**Aviso de direcciones gemelas.** Quien quiere suplantar un sitio onion genera claves hasta conseguir
una dirección que empieza, o termina, igual que la auténtica, porque casi nadie mira más que los
extremos. Cuando pides una dirección `.onion` que comparte al menos cuatro caracteres iniciales, o
cuatro finales, con un buscador o acceso verificado sin ser él, WoDW no la abre: la pestaña muestra
las dos direcciones, explica el riesgo y ofrece abrir la verificada con un botón. Solo un segundo
botón, explícito, abre la otra. El final se cuenta sin la última letra, porque todas las direcciones
v3 acaban en «d». Los dos umbrales están en `[seguridad]`.

Puedes añadir buscadores en la sección `[motores]` de `wodw.toml` y accesos en `[accesos]`. Lo que
añadas sin indicar su fiabilidad se muestra como «sin verificar». WoDW comprueba al arrancar que
cada dirección `.onion` sea v3 y supere su suma de control, así que una dirección mal copiada se
rechaza en lugar de fallar en silencio. Excavator no viene porque no existe ninguna dirección
fiable que poner, y la Hidden Wiki tampoco, porque tiene decenas de copias y casi todas son trampas.

## 3. Visor «Safest»

WoDW no ejecuta nada de lo que descarga. Cada archivo se abre en un proceso aislado y sin red, y al
navegador solo llegan datos reconstruidos desde cero, que este vuelve a comprobar antes de
mostrarlos. Antes de entregar un archivo a ningún decodificador, WoDW lo identifica por su
contenido, sin hacer caso de lo que diga el servidor, y revisa que su estructura interna sea
coherente. Solo se abren los formatos de una lista cerrada; los ejecutables, los documentos y
cualquier otro formato ni se procesan ni se guardan.

**Texto.** De las páginas HTML, XHTML y de texto plano se muestran el título, el texto y los
enlaces, y solo se pueden pulsar los enlaces `http` y `https`. Antes de mostrarlo, el texto se
limpia: se quitan los caracteres de control, las marcas que invierten la dirección de la escritura
(el truco conocido como *Trojan Source*) y los caracteres invisibles, como los de anchura cero o las
etiquetas Unicode, que pueden esconder mensajes. Después se normaliza a NFC, para que dos palabras
que parecen iguales lo sean de verdad, y se traducen las entidades HTML habituales (`&mdash;`,
`&aacute;`…). Si el texto de un enlace aparenta una dirección distinta de la real, o si el destino
usa un nombre internacionalizado (`xn--`) que podría imitar a otro, el enlace aparece marcado con
un aviso y la dirección verdadera. El texto tiene un tope de longitud y, si se recorta, se avisa.

WoDW incluye fuentes para los alfabetos latino, cirílico, griego, árabe, persa, chino, japonés,
coreano, georgiano y jemer. El árabe, el persa y el jemer se ven, pero con las letras sueltas, sin
unirse como lo haría un navegador corriente.

**Imágenes.** Admite PNG, JPEG, GIF (solo el primer fotograma), WebP, BMP, TIFF, ICO, QOI y AVIF.
Cada imagen se reconstruye píxel a píxel y pierde todos sus metadatos. El tamaño máximo es 4K, es
decir, 3840 × 2160 en cualquier orientación, y se comprueba en la cabecera antes de decodificar, de
forma que una imagen preparada para ocupar gigas al descomprimirse se rechaza sin llegar a abrirse.

**Audio.** Admite MP3, OGG/Vorbis, Opus, FLAC, WAV y AAC/M4A. Sea cual sea el original, el sonido
sale siempre a 48 kHz y en estéreo. Antes y después de cambiar la frecuencia pasa por un filtro
que elimina todo lo que está por encima de 18 kHz, donde podrían esconderse ultrasonidos usados para
rastrear dispositivos, y un limitador impide que supere −1 dBFS, para que ningún archivo pueda dar
un golpe de volumen dañino.

**Vídeo.** Admite MP4 (con H.264 y AAC) y WebM (con AV1 y Opus o Vorbis), hasta 4K. Cada fotograma
se vuelve a dibujar a partir de sus píxeles y el sonido pasa por la misma cadena que el audio. Del
archivo original no sale nada más: ni metadatos, ni subtítulos, ni pistas ocultas.

**Nada se reproduce ni se descarga por su cuenta.** El audio y el vídeo esperan a que pulses
«Reproducir», y tienes botones para pausar, parar y ajustar el volumen, que solo puede bajarse. La
reproducción se detiene sola si cambias de pestaña, navegas a otra cosa, se purga la sesión o
pulsas el pánico. Las imágenes, audios y vídeos que contiene una página aparecen en una lista
debajo del texto, y ninguno se descarga hasta que lo pulsas.

**Letterboxing.** El área de contenido se redondea a pasos de 200 × 100 píxeles para que el tamaño
exacto de tu ventana no sirva para identificarte.

## 4. Aislamiento

Cada recurso descargado se procesa en un proceso aparte, encerrado y de usar y tirar, que en la
documentación técnica se llama sub-Worker efímero. Si un archivo malicioso lograra engañar a un
decodificador, se encontraría atrapado en ese proceso, sin red y a punto de desaparecer.

En Windows, ese proceso se ejecuta dentro de un AppContainer sin ningún permiso, una jaula del
propio sistema que le impide abrir cualquier conexión de red. Además tiene activadas las
mitigaciones de proceso de Windows, funciona con integridad baja y está dentro de un Job Object que
limita su memoria. En Linux y Tails el encierro se hace con `prctl`, Landlock y seccomp, que le
impiden crear procesos, abrir archivos y abrir conexiones de red, y su memoria se limita con
`RLIMIT_AS`. Además, el proceso solo puede usar una lista cerrada de llamadas al sistema, las que se
ha medido que necesita; cualquier otra lo mata en el acto, y nunca puede pedir memoria ejecutable. Esto está
comprobado en Linux 6.6; en Tails todavía no se ha probado.

Ni el pánico, ni un fallo, ni quedarse sin memoria dejan en el disco un volcado con lo que había en
pantalla: WoDW se cierra sin pasar por el sistema de informes de errores.

## 5. Defensa automática

La aplicación se protege sin que tengas que pulsar nada. Bloquea durante la sesión los sitios que
envían respuestas o contenido hostil, cambia los circuitos ante una amenaza y borra la pestaña
afectada. Si detecta un compromiso grave, como un proceso aislado que intenta salir de su encierro
o unos señuelos alterados, ejecuta el pánico por su cuenta. Las pestañas y el historial se borran
tras 30 minutos sin uso, un plazo que puedes cambiar, y también al cerrar la ventana.
Asimismo, el portapapeles se vacía de forma efímera tras 15 segundos (`[seguridad] segundos_portapapeles = 15`) si contiene texto copiado desde WoDW (enlaces, texto o direcciones onion), comprobando la huella SHA3-256 para no interferir si has copiado otro contenido externamente; la purga es inmediata ante el pánico, el cierre o la purga amnésica por inactividad. Funciona en Windows y en Linux con X11; sin servidor gráfico no hay portapapeles y la copia se olvida. Con Wayland (vía XWayland) no está comprobado.

Todos los decodificadores y analizadores que reciben datos desde la red Tor (HTML, imágenes de todos los formatos soportados, flujos HTTP comprimidos y chunked, audio y vídeo) están sometidos a arneses de fuzzing determinista con 2.500 iteraciones y semillas fijas que comprueban que las entradas maliciosas o corruptas no provocan pánicos.

También puedes pulsar el botón del pánico tú mismo, o la tecla `Esc` tres veces seguidas. Al pasar
el ratón por encima del botón, una viñeta explica lo que hace. El panel defensivo muestra los
incidentes de la sesión y la respuesta que se aplicó a cada uno.

**Ventana invisible a capturas de pantalla.** En Windows, WoDW activa de serie la protección de la ventana frente a capturas y grabadores de escritorio (`[seguridad] anti_captura = true`). La ventana se vuelve invisible o negra para software de captura de pantalla y herramientas de videoconferencia/grabación (usando `SetWindowDisplayAffinity` con `WDA_EXCLUDEFROMCAPTURE` en Windows 10 2004+ y `WDA_MONITOR` en versiones anteriores; en Linux X11/Wayland o entornos sin soporte se emite un aviso informativo en el registro). **Límites de seguridad:** esta medida protege frente a software estándar de captura a nivel de usuario; no puede proteger frente a una cámara física orientada a la pantalla ni frente a un administrador local del sistema, drivers en modo kernel o herramientas con privilegios de depuración de pantalla. Además, impide que el propio usuario tome capturas de pantalla de la ventana a menos que desactive la opción con `anti_captura = false`.

## 6. Registro de la sesión y versiones

El botón «Registro» abre un panel donde puedes activar un registro de lo que pasa durante la
sesión, para revisarlo después. Eliges qué apunta: «Seguridad» guarda los sucesos de seguridad sin
ninguna página visitada, y «Completo» lo apunta todo, direcciones incluidas. También eliges cómo se
guarda: en modo «Manual» solo cuando pulsas «Guardar registro ahora», y en modo «Automático» cada
vez que cierras WoDW con normalidad. Cada opción explica para qué sirve y qué consecuencias tiene,
y las dos más reveladoras piden confirmación antes de activarse. El pánico borra el registro sin
guardarlo.

Al conectarse a Tor, WoDW consulta en GitHub, a través de Tor, si hay una versión posterior y, si la
hay, la anuncia con su enlace. Nunca descarga ni instala nada. La consulta se puede desactivar en
`wodw.toml`.

## 7. Señuelos

WoDW puede dejar archivos señuelo en el disco, si lo activas, y mantiene en memoria una página
trampa y una firma que comprueba cada poco tiempo. Si alguien toca cualquiera de ellos, es señal de
que el equipo está comprometido y se dispara la defensa automática.

## 8. Configuración

Todos los ajustes viven en un archivo opcional, `wodw.toml`. El archivo `wodw.ejemplo.toml` explica
cada opción con su valor por defecto. Si el archivo tiene un error, la aplicación no arranca y dice
qué campo falla, para que nunca funcione con una configuración distinta de la que crees.

## 9. Presentación

WoDW tiene su propio icono en la ventana, en la barra de tareas y en el archivo `.exe` de Windows.
Es portable y no necesita instalación: dos ejecutables, la aplicación y el proceso aislado, que van
juntos en la misma carpeta.
