# El pórtico
Omarchy desktop journal: Rust/Tauri, Firebase, per-user client-side encryption. Visual source: ../design/diario-estoico/02-el-portico.html relative to project root.

## Specs
S1 «me gusta el El pórtico, quiero este»; «con los nombre de los libros editables asi cualquier podria usarlo por defecto los 2 principales seran Mi Sombra, Mi Virtud y Mi Super Yo».
S2 «as el tiempo ajustable maximo 30seg»; «si paro a pensar el texto se \"borra\" de la hoja pero se guardo por detras»; no visible countdown. Per-book draft survives restart; clear only after durable save.
S3 «no quiero que se cierre quiero que selle la hoja, y vuelva atras a leer»; «si quiero poder leerlo como un libro pero no poder cambiarlo».
S4 «conectarlo a una base de datos de firebase»; «Sí, ni el administrador puede leerlas». Account isolation, client-side encryption using established libraries, recovery independent of Firebase; do not deploy without authorization.

## Tasks
T1 S1–S3 UI, rename, writer and reader; worker; commit pending.
T2 S2–S4 Native desktop, durable encrypted account-bound data, Firebase integration, setup/tests; worker; commit pending.
T3 S1–S4 Integrate, build, independent security verification and visual checks; parent; commit pending.

## Log
L1 «perfecto me encanta implementalo crealo,»
L2 «quiero poder hacer de esto algo escalable asi que pensemoslo para usuario de una vez con los nombre de los libros editables asi cualquier podria usarlo por defecto los 2 principales seran Mi Sombra, Mi Virtud y Mi Super Yo»
L3 User chose end-to-end encryption, including against privileged database reads. No credentials or Firebase project supplied.
L4 «no quiero que se cierre quiero que selle la hoja, y vuelva atras a leer» (actualiza S3: sellar ahora no cierra la aplicación; vuelve a la lectura).
