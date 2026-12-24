# Remember recovery file
Optional local convenience after email/password authentication; no persistent auth session.

## Specs
S1 «correo y clave de bloqueo se puedan recordar por ejemplo elegir la ubicacion del archivo de la clave y que lo recuerde con tenerlo ahi te muestre la ventana y que le des confirmar».
S2 «Pedir contraseña, pero no el código largo». Remember email and account-specific chosen file location only; never persist password, token or key. Explicit confirm before reading the file. Missing/wrong file must not replace diary; keep manual unlock and allow reselect/forget.

## Tasks
T1 S1–S2 native local preferences and native file selection/recovery; commit pending.
T2 S1–S2 opt-in sign-in and unlock UI and user guide; commit pending.
T3 S1–S2 integration/verification; commit pending.

## Log
L1 «cosas como , correo y clave de bloqueo se puedan recordar por ejemplo elegir la ubicacion del archivo de la clave y que lo recuerde con tenerlo ahi te muestre la ventana y que le des confirmar pero no quiero tener que poner todo el tiempo esta clave ,»
L2 «Pedir contraseña, pero no el código largo».
