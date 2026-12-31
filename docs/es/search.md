# Buscar

## Tablas, consolas y archivos
menu: Navegar > Ir a
key: go-to

Puede buscar por nombre tablas, columnas, consolas, archivos recientes, comandos y ajustes. Pulse {go-to}, escriba parte del nombre y seleccione un elemento de la lista.

![Tablas y columnas con cust en el nombre](go-to)

## Comandos
menu: Ayuda > Buscar comando
key: commands

Puede buscar cualquier comando de ripgrip por su nombre y ejecutarlo.

## Texto en archivos
menu: Editar > Buscar en archivos
key: find-in-files

Puede buscar texto en todas las consolas y en las carpetas del panel **Archivos**. Se admiten expresiones regulares.

Para reemplazar texto, pulse {replace-in-files}. Antes del reemplazo se muestran todas las coincidencias, y puede excluir las que no desee reemplazar.

Con **Patrón SQL** puede buscar SQL por su estructura. Los nombres entre signos `$` representan cualquier SQL, y se ignoran los saltos de línea y los comentarios. Por ejemplo, `nvl($a$, $b$)` encuentra todas las llamadas a `nvl` con dos argumentos, que puede reemplazar por `coalesce($a$, $b$)`.

## Valores en tablas
menu: Editar > Buscar en los datos
key: find-in-data

Si no sabe qué tabla contiene un valor, puede buscarlo en los datos de todas las tablas.

![Tres productos con la palabra lamp](find-in-data)

La búsqueda ejecuta una consulta para cada tabla. El tiempo y el número de filas por tabla están limitados, por lo que es posible que no se muestren algunas coincidencias de las tablas grandes.

: Esta función solo está disponible para bases de datos SQL. No se busca en las columnas binarias.

## Ir atrás y adelante
key: back forward

Para volver a la posición anterior, pulse {back}. Para avanzar de nuevo, pulse {forward}. Para ir a la posición de la última edición, pulse {last-edit}.

## Marcadores
menu: Navegar > Alternar marcador
key: bookmark

Puede agregar marcadores a líneas y pestañas. Los marcadores se muestran en el panel **Marcadores**, donde también puede agregar una nota a cada uno.
