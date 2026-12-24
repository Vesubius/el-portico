# El Pórtico

Diario personal estoico para Omarchy. Elegí uno de tus tres libros, escribí a tu ritmo y tocá **Sellar ahora** para volver a leer la página sin poder modificarla. El título de la hoja muestra en qué libro estás escribiendo, incluso si lo renombraste.

![Escritura en un libro renombrado, con texto ficticio](docs/images/escritor.png)

[Guía de uso con capturas](docs/uso.md): cómo abrir el diario, guardar la clave de recuperación, renombrar libros y leer las hojas selladas. Las imágenes usan datos ficticios.

Aplicación de escritorio desarrollada con Rust/Tauri, Firebase Auth/Firestore y cifrado del lado del cliente. El frontend se encuentra en `web/` y se comunica con el backend nativo mediante el único comando de Tauri documentado en `web/bridge.md`:

```js
await window.__TAURI__.core.invoke('journal', { action, payload });
```

Los errores devuelven `{ code, message }` con un mensaje seguro en español para el usuario. Las contraseñas, claves de recuperación y contenido del diario en texto plano no se incluyen en los errores ni en los registros.

## Backend implementado (`src-tauri/`)

- Identificadores fijos de libros: `sombra`, `virtud`, `superyo`; nombres predeterminados: `Mi Sombra`, `Mi Virtud`, `Mi Super Yo`. Al renombrarlos se eliminan los espacios de los extremos y se validan nombres no vacíos de hasta 60 caracteres.
- **S2** — `pauseSeconds` es un entero de 1 a 30 (30 por defecto), persistente por cuenta. `stash` agrega de forma duradera fragmentos cifrados del borrador oculto por libro y cuenta, identificados mediante `fragmentId` (operación idempotente: prevalece el primer contenido guardado). El frontend gestiona el temporizador silencioso ajustable y el vaciado visual de la hoja; el backend garantiza la persistencia. Los borradores sobreviven a los reinicios y solo se limpian después de un sellado duradero.
- **S3** — `seal_now` agrega atómicamente el fragmento final, guarda la entrada inmutable combinada (escritura duradera de solo creación con `fsync`), limpia de forma persistente el borrador del libro mediante un marcador de eliminación cifrado y devuelve `{}` sin cerrar la aplicación. Si falla, devuelve un error y conserva el borrador intacto. El frontend limpia el editor, regresa al lector y carga las entradas seleccionando la hoja sellada más reciente, que se muestra en modo de solo lectura (`vuelve a la lectura`). Repetir la misma combinación de `bookId` y `fragmentId` nunca duplica una entrada. `list_entries` devuelve las entradas en orden cronológico con `createdAt` en formato ISO-8601; no existe una acción para actualizar o eliminar entradas. `seal_now` combina los fragmentos no vacíos de cada campo con `"\n\n"` y guarda `Sin anotar.` cuando uno de los lados está vacío (de acuerdo con la referencia visual).
- **S4** — Firebase Auth REST (correo electrónico y contraseña, tokens de identidad y renovación en memoria) y sincronización mediante Firestore REST. El UID siempre proviene de la sesión verificada de Firebase, nunca de los datos enviados por el solicitante. Cada registro local y cada `payload` de Firestore se cifra en el cliente. La clave de recuperación pertenece al usuario, se devuelve una sola vez mediante `create_key`, nunca se guarda en disco ni se envía a Firebase por parte de la aplicación, y permite verificar y desbloquear la bóveda independientemente de la recuperación de la cuenta de Firebase.
- La configuración de la ventana de Tauri habilita `app.withGlobalTauri` para que el puente del frontend pueda llamar a `window.__TAURI__.core.invoke('journal', ...)` tal como se documenta en `web/bridge.md`. La aplicación establece una política de seguridad de contenido (CSP) restrictiva y exclusivamente local: scripts, estilos y fuentes locales (`'self'`), imágenes únicamente `data:`, sin orígenes externos ni `unsafe-inline` o `unsafe-eval`. `connect-src` se limita al IPC de Tauri (`ipc: http://ipc.localhost`). La vista web no realiza solicitudes de red; las comunicaciones con Firebase Auth y Firestore se realizan desde Rust nativo.
- Almacenamiento con prioridad local en el directorio de datos de la aplicación de cada plataforma: `accounts/<uid>/meta.enc`, `accounts/<uid>/drafts/<bookId>.enc`, `accounts/<uid>/entries/<bookId>/<entryId>.enc`. Las escrituras utilizan permisos privados cuando la plataforma lo admite, archivo temporal + `fsync` + renombrado atómico para registros reemplazables, y archivo temporal + `fsync` + creación atómica mediante enlace duro para entradas inmutables nuevas.

### Preferencias locales opcionales de inicio de sesión y recuperación

`preferences.json`, junto a `accounts/`, puede guardar el último correo electrónico cuyo almacenamiento autorizó el usuario y la ruta de un archivo de recuperación por UID autenticado. Estas preferencias son locales, no se sincronizan ni se cifran (permisos privados `0600` en Unix). Nunca incluyas un secreto en el nombre del archivo. Seleccionar un archivo implica autorizar explícitamente que se recuerden tanto el correo como la ruta. Esta función no guarda contraseñas, sesiones, tokens, contenido del archivo ni claves. El archivo de exportación independiente que el usuario eligió descargar **sí** contiene la clave; protegelo.

En Linux, el selector nativo utiliza `/usr/bin/zenity`. Si no está disponible, sigue siendo posible desbloquear manualmente. Solo **Confirmar y desbloquear** abre el archivo, aceptando archivos regulares de texto UTF-8 de hasta 64 KiB con un código de recuperación en una línea propia; en Unix, seleccioná el archivo mismo, no un enlace simbólico. Volver a seleccionar, cancelar u olvidar nunca sobrescribe el diario ni elimina la exportación. Consultá la [Guía de uso](docs/uso.md#entrar-sin-volver-a-escribir-el-código-largo).

### Criptografía y bibliotecas auditadas

- `ring` 0.17 de Rust es el único proveedor de primitivas criptográficas: cifrado autenticado AEAD AES-256-GCM, HKDF-SHA256, SHA-256 y el generador criptográficamente seguro del sistema operativo (CSPRNG, `SystemRandom`). Se utiliza esta implementación establecida y auditada, respaldada por BoringSSL, en lugar de criptografía escrita manualmente.
- Clave de recuperación: 32 bytes aleatorios (256 bits de entropía), codificados como `epk1_<base64url-no-pad>`. Al generarse con entropía completa, no se necesita una función de derivación de claves basada en contraseñas. La clave de la bóveda se deriva mediante HKDF-SHA256 con una sal de dominio vinculada al UID de la cuenta (`el-portico:kdf-salt:v1:<uid>`).
- Cada envoltorio cifrado utiliza un nonce nuevo de 96 bits y datos adicionales autenticados (AAD) vinculados a `el-portico:v1:<uid>:<kind>[:<bookId>[:<entryId>]]`. Mover un archivo entre cuentas, libros o registros provoca un fallo de autenticación GCM. La clave derivada se mantiene únicamente en memoria mientras la bóveda está desbloqueada y se sobrescribe con ceros al liberarla.
- HTTP/TLS utiliza el cliente bloqueante `reqwest` con rustls (sin dependencia nativa de OpenSSL). JSON, base64 y serde solo se encargan de la codificación. No se utiliza el SDK de Firebase para JavaScript ni Firebase Analytics.

#### Formato de los registros cifrados

Ejemplo de envoltorio JSON cifrado proporcionado para documentar el formato:

```json
{
  "v": 1,
  "alg": "AES-256-GCM",
  "nonce": "7c-S8-_cMhI9vUA3",
  "ciphertext": "ahAYzLjXuB7-0dUlfRDU1MquhNXo6E2URRrreQ1ydGPMATqZXRNDAHhP_-XPOsQlFbtn-4JmR5IAv2iEzD0IXL-e6t-nTXep51adn3PlI48HGcZt35ZbjQ_rpQcb6gIojVW2MXP0Y4Gnkeb1Adqvj_jnqqJnWHvjBg2-JQXO91hACMrIKwst6x_AYncJb306tkfQ0l4_iVRoXpM_mXCOHNuc4WvzncEi1XHk1fBQMPO0oHhc2mxK1bpxAADxDBEMLUyAu-Uwz1DJS4aekUIzT9qNx9oQ"
}
```

| Campo | Descripción |
| --- | --- |
| `v` | Versión del formato del envoltorio cifrado. |
| `alg` | Identificador del algoritmo de cifrado autenticado AES-256-GCM. |
| `nonce` | Valor de 96 bits, representado en Base64 URL-safe en el ejemplo. Debe ser único para cada operación de cifrado con la misma clave. |
| `ciphertext` | Representación codificada del contenido cifrado. AES-GCM también autentica los datos mediante una etiqueta de autenticación. |

El nonce no es una clave secreta. El envoltorio no contiene la clave de recuperación. Para descifrar y autenticar el contenido se necesitan la clave correspondiente y los AAD correctos. El ejemplo ilustra el formato; no constituye un vector de prueba verificado.

### Restricciones de la clave de recuperación (leer antes de depender de la recuperación)

- La copia independiente de la clave de recuperación del usuario es la única forma de descifrar los datos cifrados locales o en la nube. La recuperación del correo o contraseña de Firebase, el propietario del proyecto y un administrador **no pueden** descifrar los datos ni restablecer esa clave.
- `create_key` se niega a ejecutarse si la cuenta local ya contiene archivos cifrados o si existe el documento remoto del perfil (una cuenta existente nunca recibe silenciosamente una clave de reemplazo). Guarda los metadatos locales cifrados y establece el perfil y los metadatos cifrados antes de devolver la clave.
- Si la aplicación falla o se cierra después de que `create_key` haya persistido los registros asociados a la clave, pero antes de que el usuario la copie o descargue, el diario existente deliberadamente **no** se sobrescribe ni se restablece. El usuario necesitará una copia de la clave de recuperación guardada previamente; no existe una vía administrativa alternativa. No se debe afirmar que una cuenta es recuperable sin esa copia independiente.
- Las claves incorrectas se rechazan sin modificar los registros locales o remotos. Esta versión no admite rotación de claves.

### Configuración pública del cliente Firebase incluida

El cliente distribuido utiliza por defecto la configuración pública del cliente web de Firebase (sin archivo `.env` ni credenciales privadas o administrativas):

- Identificador del proyecto: `el-portico-e82a0`
- Clave pública de API web: `AIzaSyDqrR3nEThWUfLL742KjVL-UxFxQ92UCr8`

Se trata de un identificador público del cliente web, no de un secreto administrativo. Las reglas de seguridad de Firestore siguen aplicando el acceso por usuario y todos los `payload` del diario se cifran del lado del cliente. Las variables de entorno permiten reemplazar los valores predeterminados para pruebas aisladas y emuladores. Cuando se configura un reemplazo, las pruebas no contactan ningún endpoint de producción: las pruebas de Rust inyectan un `HttpTransport` en memoria o un servidor de prueba local de un solo uso, y las pruebas de reglas utilizan exclusivamente emuladores de Firebase.

| Variable | Propósito |
| --- | --- |
| `EL_PORTICO_FIREBASE_PROJECT_ID` | Reemplazar el identificador del proyecto. |
| `EL_PORTICO_FIREBASE_API_KEY` | Reemplazar la clave pública de API web. |
| `EL_PORTICO_FIREBASE_AUTH_BASE_URL` | Reemplazar la URL base de Identity Toolkit (por ejemplo, un servidor simulado). |
| `EL_PORTICO_FIREBASE_TOKEN_URL` | Reemplazar la URL de renovación segura de tokens. |
| `EL_PORTICO_FIRESTORE_BASE_URL` | Reemplazar la URL base de Firestore REST. |
| `EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST` | Por ejemplo, `127.0.0.1:9099`; dirige las URL de autenticación y tokens a localhost. |
| `EL_PORTICO_FIRESTORE_EMULATOR_HOST` | Por ejemplo, `127.0.0.1:8080`; dirige Firestore REST a `http://host/v1`. |

### Esquema y reglas de Firestore (`firebase/`)

Solo existen documentos por usuario. Cada documento que no sea el perfil contiene un único campo de texto `payload` con un envoltorio AES-256-GCM cifrado del lado del cliente:

- `users/{uid}` — perfil de solo creación `{ schema: 1 }` (sin material criptográfico de clave).
- `users/{uid}/sealed_meta/main` — metadatos cifrados (nombres de libros y pausa).
- `users/{uid}/encrypted_drafts/{bookId}` — borrador cifrado o marcador de borrado del borrador.
- `users/{uid}/encrypted_entries/{bookId}__{entryId}` — entrada cifrada inmutable.

`firebase/firestore.rules` permite el acceso únicamente al propietario autenticado, valida la estructura y el tamaño de `payload`, restringe los identificadores de libros y el patrón de identificadores de entradas, deniega la actualización y eliminación del perfil y de las entradas (inmutables), y deniega la eliminación de metadatos y borradores. Se rechazan las rutas desconocidas y las solicitudes no autenticadas. Las lecturas privilegiadas mediante Firebase Admin SDK eluden las reglas, por lo que la confidencialidad depende del cifrado del lado del cliente: Firestore solo contiene texto cifrado y metadatos de UID, rutas y tiempos.

### Sincronización y limitaciones del funcionamiento sin conexión

- `sync` es explícito y oportunista; el frontend puede invocarlo después del desbloqueo. Requiere una cuenta desbloqueada. Los tokens se renuevan mediante el endpoint de renovación cuando están próximos a caducar.
- En los metadatos y borradores prevalece la última escritura según el campo cifrado `updated_at`. Los borradores limpiados se representan mediante marcadores de eliminación, de modo que un sellado se propaga sin restaurar borradores antiguos. Las entradas son de solo creación tanto local como remotamente (`documents.createDocument` de Firestore devuelve 409 si el documento ya existe, y las reglas deniegan actualizaciones y eliminaciones de entradas). Las entradas selladas existentes nunca se sobrescriben. Si dos dispositivos sellan el mismo identificador de entrada con contenido diferente, las entradas locales inmutables se conservan y la entrada remota existente permanece intacta (sin fusión ni sobrescritura).
- Tras iniciar sesión y desbloquear localmente con éxito, las operaciones locales (`stash`, `seal_now`, `has_draft`, `list_entries`, `set_pause`, `rename_book`) no realizan solicitudes de red. El desbloqueo local y el descifrado no requieren Firestore. Los fallos de `sync` devuelven `network_error` o `firestore_error` y nunca eliminan datos locales; se puede reintentar más adelante.
- **Limitaciones conocidas:** por diseño, los tokens de Firebase Auth se mantienen únicamente en memoria, por lo que reiniciar la aplicación requiere acceso a la red para volver a iniciar sesión (no es posible autenticarse tras un reinicio sin conexión). En un dispositivo nuevo sin metadatos locales, `unlock` lee una vez los metadatos cifrados de Firestore para verificar la clave del usuario y cargar las preferencias de la cuenta; utiliza únicamente la clave del usuario para descifrar y nunca transmite material criptográfico de clave. No existe un indicador de cola de sincronización sin conexión, rotación de claves ni recuperación del lado del servidor.

## Configuración del entorno (herramientas locales al proyecto, sin instalaciones globales)

El entorno de desarrollo proporciona Rust en `el-portico/.toolchain` (ignorado por Git). Utilizalo desde el proyecto sin instalar nada globalmente ni fuera del repositorio o del directorio temporal:

```bash
cd el-portico
export RUSTUP_HOME="$PWD/.toolchain/rustup"
export CARGO_HOME="$PWD/.toolchain/cargo"
export PATH="$PWD/.toolchain/cargo/bin:$PATH"
cargo --version
```

Para ejecuciones aisladas con emuladores, configurá los reemplazos en línea (nunca incluyas archivos `.env` en los commits):

```bash
EL_PORTICO_FIREBASE_PROJECT_ID=demo-el-portico \
EL_PORTICO_FIREBASE_API_KEY=test-key \
EL_PORTICO_FIREBASE_AUTH_EMULATOR_HOST=127.0.0.1:9099 \
EL_PORTICO_FIRESTORE_EMULATOR_HOST=127.0.0.1:8080 \
cargo test --test backend
```

## Ejecución de pruebas

Ejecutá desde `el-portico/src-tauri` con el entorno de herramientas locales al proyecto configurado anteriormente:

```bash
cargo test                       # Todas las suites de Rust, incluidas remember_file y local_mock_seal_read
cargo test --test backend        # Comportamiento S2-S4, criptografía, almacenamiento, sincronización, aislamiento de cuentas y condiciones de carrera
cargo test --test http_transport # Transporte JSON y formularios con reqwest/rustls de producción contra localhost
cargo test --test config         # withGlobalTauri y CSP restrictiva exclusivamente local con IPC de Tauri
cargo check --all-targets        # Biblioteca, binario de Tauri y pruebas
cargo build                      # Binario nativo con recursos web integrados
```

Las pruebas de comportamiento utilizan transportes simulados y directorios temporales dentro del directorio temporal del sistema (se limpian al finalizar las pruebas). Nunca contactan el proyecto de producción incluido ni Firebase real.

### Pruebas de reglas de Firestore (`firebase/`)

Las pruebas de reglas utilizan exclusivamente Firebase Emulator Suite; no implican ningún despliegue:

```bash
cd el-portico/firebase
npm install --no-fund --no-audit   # Solo node_modules local (ignorado); sin instalación global
firebase emulators:exec --only firestore --project demo-el-portico \
  "node test/firestore.rules.test.js"
```

`firebase/test/firestore.rules.test.js` cubre el acceso del propietario, la denegación de acceso entre usuarios y de usuarios anónimos, la validación del esquema del perfil y la denegación de su actualización y eliminación, la validación de documentos que solo contienen `payload`, los identificadores válidos de libros, las entradas inmutables (sin actualización ni eliminación) y la denegación de rutas desconocidas. La suite de pruebas de Rust no requiere el emulador; las pruebas de reglas requieren Java y las dependencias locales de desarrollo de npm declaradas en `firebase/package.json`.

## Despliegue y límites de las credenciales

Esta configuración del repositorio no despliega nada. No se deben desplegar reglas de Firestore, funciones ni hosting sin autorización explícita. Las claves privadas, las credenciales de cuentas de servicio, las credenciales de Admin SDK y los archivos `.env` no deben formar parte de este repositorio.

La clave de API incluida es la clave pública del cliente web de Firebase y no debe confundirse con credenciales administrativas. Las reglas de seguridad de Firebase deben desplegarse y actualizarse únicamente mediante un proceso de publicación autorizado.
