# Guía de uso de El pórtico

El pórtico es un diario estoico de escritorio con tres libros y cifrado en el
dispositivo. Cada hoja separa lo que **no depende de mí** de lo que **sí
depende de mí**: lo que elijo hacer con lo que pasa.

> **Sobre las capturas:** todas las imágenes de esta guía se tomaron con datos
> sintéticos desechables en un navegador aislado, usando un puente simulado que
> no forma parte de la aplicación empaquetada. El correo
> `demo.sintetica@ejemplo.invalid`, las hojas y la clave de recuperación que
> aparecen son ficticios: no provienen de ninguna cuenta, diario ni clave real.

## Primer acceso y cuenta

Al abrir la aplicación por primera vez se entra o se crea una cuenta con correo
y contraseña. La cuenta sirve para aislar y sincronizar los datos cifrados; la
clave que descifra las hojas se crea aparte, en este dispositivo.

1. **Crear cuenta:** después de registrarte, la aplicación te pide crear tu
   clave de cifrado. Es un paso distinto del simple inicio de sesión.
2. **Guardar el código de recuperación:** se muestra una sola vez. Copialo o
   descargalo y guardalo en un lugar seguro. Sin ese código no se pueden
   recuperar las hojas cifradas, ni siquiera el administrador.
3. **Confirmar:** marcá «Guardé este código en un lugar seguro» y continuá.
4. **Entrar desde otro dispositivo:** iniciá sesión con tu cuenta y, cuando la
   aplicación pida desbloquear la clave, ingresá el código de recuperación.
   En un dispositivo nuevo hace falta conexión para verificar la clave contra los datos cifrados. Si ya tenés esos datos locales, el desbloqueo posterior al inicio de sesión es local.
5. **Cerrar sesión:** usá «Salir» en el encabezado. La clave local se bloquea y
   se limpia de la sesión.

![Pantalla de recuperación con una clave sintética](images/recuperacion.png)

*La pantalla de clave de recuperación. La clave mostrada en la captura es un
ejemplo sintético y no sirve para abrir ningún diario.*

## Entrar sin volver a escribir el código largo

1. En **Entrar** o **Crear cuenta**, marcá **Recordar mi correo en este dispositivo** si querés que aparezca la próxima vez. Siempre se pide la contraseña. Para quitar solo esa sugerencia, desmarcá la casilla y entrá con ese correo.
2. En el lector o en **Desbloqueá tu diario**, marcá **Recordar mi correo y la ubicación del archivo que elija** y tocá **Elegir archivo…**. Elegí el `.txt` que descargaste al crear la clave. Cancelar conserva la elección anterior. Elegirlo **no** lo lee ni abre el diario.
3. La próxima vez, entrá con tu contraseña, revisá el nombre del archivo y tocá **Confirmar y desbloquear**. Solo entonces se lee el archivo para comprobar la clave. No se guarda la sesión ni se copia la clave a las preferencias.

Si moviste el archivo o elegiste uno incorrecto, usá **Elegir otro archivo…** o pegá el código en **Código de recuperación**. No crees una clave nueva. **Olvidar archivo** quita la ubicación de esa cuenta y la sugerencia de correo si coincide; no borra el archivo ni las hojas.

El nombre y la ubicación no son una copia de seguridad. Conservá el archivo original protegido y una copia segura separada. En un dispositivo compartido, evitá recordar el correo o la ubicación.

## Leer las hojas

La pantalla de lectura muestra los tres libros como puertas. Por defecto se
llaman **Mi Sombra**, **Mi Virtud** y **Mi Super Yo**, pero cada persona puede
renombrarlos.

- Tocá una puerta para abrir ese libro.
- Las hojas selladas se leen como un libro: usá **← Anterior** y **Siguiente →**
  o las flechas del teclado cuando el foco no está en un campo de texto.
- La etiqueta **Solo lectura** indica que una hoja sellada no se edita ni se
  borra.
- Si un libro todavía no tiene hojas, se muestra un estado vacío real, sin
  páginas de ejemplo.
- El botón **Escribir en [nombre del libro]** abre una hoja nueva en el libro
  que estás leyendo.

![Lector con libros y una hoja sellada](images/lector.png)

*Lector con los nombres por defecto y una hoja sellada sintética.*

## Escribir una hoja

Al tocar **Escribir** (o «Escribir en…»), el encabezado principal indica con
claridad el libro actual:

> **Escribiendo en: [nombre actual del libro]**

El nombre se actualiza al cambiar de libro, al entrar al escritor y después de
renombrarlo. Si el nombre es largo, se acomoda en el encabezado sin perder el
contexto.

En la hoja hay dos campos:

- **Fuera de mi poder (opcional):** el día, la mirada ajena, el resultado. Se
  puede dejar vacío.
- **En mi poder (lo que elijo):** la respuesta, el gesto o el próximo paso.

### Pausa y texto «en espera»

La preferencia **Guardar borrador oculto tras** acepta un entero de **1 a 30
segundos**. No hay ningún contador visible.

Si hacés una pausa mientras escribís:

1. Lo escrito pasa a una vista **en espera** de solo lectura y la hoja editable
   queda vacía para que sigas escribiendo texto nuevo.
2. Mientras el guardado está en curso, la vista muestra «Guardando detrás de la
   hoja…» / «En espera». El texto todavía no se anuncia como guardado.
3. Cuando el guardado durable se confirma, la vista en espera desaparece y el
   texto queda guardado detrás de la hoja. El texto nuevo que escribiste
   mientras tanto se conserva en la hoja.
4. Si el guardado falla, la vista en espera sigue visible con el aviso «No se
   pudo guardar este texto» / «Sin guardar». Podés usar **Reintentar guardado**:
   se reutiliza el mismo identificador de fragmento para no duplicar nada, y el
   texto nuevo de la hoja no se pierde.

![Texto en espera de guardado y hoja editable](images/en-espera.png)

*Vista en espera de solo lectura arriba y hoja editable para seguir escribiendo
abajo.*

### Sellar ahora

**Sellar ahora** confirma todo lo pendiente, une los fragmentos guardados
detrás de la hoja con el texto final en el orden en que se escribieron, crea
una hoja inmutable y vuelve a la lectura con la hoja sellada seleccionada. La
hoja sellada se puede leer, pero no editar ni borrar. Si hay un texto en espera
que no se pudo guardar, el sellado no avanza hasta resolverlo.

![Escritor con el nombre del libro en el encabezado](images/escritor.png)

*Escritor con el nombre actual del libro en el encabezado. En esta captura el
libro se renombró a «Cuaderno de la tarde» para mostrar que el título sigue al
libro actual.*

## Renombrar los libros

Desde la lectura, tocá **Renombrar** en la cabecera del libro abierto. El nombre
se recorta y admite entre 1 y 60 caracteres. El cambio se guarda en la cuenta y
se refleja en las tres puertas, en el botón de escritura y en el encabezado
**Escribiendo en: …**. Los nombres por defecto son **Mi Sombra**, **Mi Virtud**
y **Mi Super Yo**.

![Diálogo para renombrar un libro](images/renombrar.png)

*Diálogo de renombrado del libro seleccionado.*

## Preferencia de guardado y privacidad

- La preferencia de pausa se guarda por cuenta y se ajusta entre 1 y 30
  segundos.
- Las hojas, los borradores y los nombres se cifran en el dispositivo antes de
  guardarse o sincronizarse; el backend y Firebase nunca reciben texto legible.
- El código de recuperación es la única forma independiente de recuperar la
  clave de cifrado. La aplicación no registra contraseñas, códigos de
  recuperación ni texto del diario en la consola.
