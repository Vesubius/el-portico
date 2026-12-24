# El Pórtico

Diario personal estoico para Omarchy. Un espacio privado para escribir, reflexionar y conocerte mejor.

Elegí uno de tus tres libros, escribí a tu ritmo y sellá tus pensamientos para volver a leerlos sin modificarlos.

![El Pórtico](docs/images/escritor.png)

## Características

- Tres libros personalizables: Mi Sombra, Mi Virtud y Mi Super Yo.
- Guardado de borradores y sellado de páginas en modo de solo lectura.
- Cifrado AES-256-GCM del lado del cliente.
- Almacenamiento local y sincronización en la nube.
- Escritura sin conexión después de iniciar sesión y desbloquear el diario.

## Descargar

Consultá las [versiones disponibles en GitHub](https://github.com/Vesubius/el-portico/releases). Elegí un archivo según tu sistema (PC Intel/AMD de 64 bits):

- **Windows 10/11:** descargá el instalador `.exe`. Las compilaciones de prueba no están firmadas; verificá el origen y el SHA-256 antes de ejecutarlas. Para desbloquear el diario en Windows podés pegar el código de recuperación; el selector de archivo recordado es por ahora exclusivo de Linux.
- **Debian/Ubuntu:** `sudo apt install ./archivo.deb`. **Fedora:** `sudo dnf install ./archivo.rpm`. Sustituí `archivo` por el nombre descargado.
- **Omarchy/Arch y otras distribuciones compatibles:** descargá la `.AppImage` y `install-linux.sh` en la misma carpeta. Ejecutá `sh install-linux.sh ./archivo.AppImage` para agregarla al lanzador de tu usuario sin `sudo`. La compatibilidad depende del sistema; no se garantiza en todas las versiones de Linux.

Usá únicamente los formatos que figuren en los archivos adjuntos de la release. Para comparar un archivo con `SHA256SUMS`, usá `sha256sum archivo` en Linux o `Get-FileHash .\archivo.exe -Algorithm SHA256` en PowerShell.

También podés descargar y compilar el código fuente. Necesitás Rust, Cargo y las dependencias de sistema de Tauri para Linux.

```bash
git clone -b feature/diario https://github.com/Vesubius/el-portico.git
cd el-portico/src-tauri
cargo build --release
```

Para ejecutar la aplicación desde el código fuente:

```bash
cargo run --release
```

## Cómo usarlo

1. Abrí El Pórtico e iniciá sesión o creá tu cuenta.
2. Generá y guardá tu clave de recuperación en un lugar seguro.
3. Elegí uno de tus tres libros.
4. Escribí tus pensamientos a tu ritmo.
5. Tocá **Sellar ahora** para conservar la página en modo de solo lectura.

Consultá la [guía de uso con capturas](docs/uso.md) para conocer todas las funciones.

## Privacidad

El contenido de tu diario se cifra en tu dispositivo antes de sincronizarse con la nube. Tu clave de recuperación no se envía a Firebase.

**Guardá tu clave de recuperación.** Si la perdés, no podrás recuperar el contenido cifrado de tu diario mediante el restablecimiento de la contraseña.

## Tecnologías

Rust · Tauri · Firebase · AES-256-GCM
