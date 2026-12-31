# Agent Memory Kit · Plan de desarrollo de la memoria local

**Estado** — Propuesta para implementar por entregas. Base revisada [`f7565c7`](https://github.com/ramongranda/agent-memory-kit/tree/f7565c7). Las herramientas `amk`, sus rutas y las cifras objetivo son propuestas. No hay resultados de rendimiento todavía.

**Objetivo** — Que una sesión nueva de cualquier agente recupere la decisión aplicable, su motivo, la evidencia y el fallo que conviene evitar. Que pueda detectar que la decisión cambió o que aún falta información. Todo con Markdown legible, un presupuesto pequeño de contexto y sin un servicio remoto obligatorio.

**Lectura rápida** — [Caso de uso](#caso) · [Diseño](#arquitectura) · [Tareas por entrega](#entregas) · [Evaluación](#evaluacion) · [Criterios](#criterios)

| Hito | Resultado que desbloquea | Esfuerzo relativo |
| --- | --- | --- |
| P0–P1 · Diagnóstico y línea base | Sabemos si falla la conexión, la consulta o la aplicación del recuerdo. | Pequeño para P0, medio para P1 |
| P2–P3 · Lectura entre sesiones | Una consulta devuelve evidencia vigente, explicable y acotada. | Medio para P2, alto para P3 |
| P4 · Escrituras | Dos clientes corrigen y olvidan sin perder cambios. | Alto |
| P5a y P5b · Experimentos independientes | Medimos si compensan el cambio de idioma, los símbolos y el grafo. | Medio para P5a, alto para P5b |
| P6–P7 · Aprendizaje y distribución | Se reutilizan soluciones verificadas y se puede migrar a otro Ubuntu. | Alto |

## Encargo listo para copiar al modelo implementador

> Trabaja en `~/workspaces/agent-memory-kit`. Lee `docs/local-memory-plan.es.md`, las instrucciones del proyecto, el instalador, sus dos helpers, las plantillas y la prueba de instalación. Contrasta el checkout con la revisión de referencia. Implementa primero **P0 y P1** en dos cambios revisables. Usa un entorno temporal y datos sintéticos. No apuntes las pruebas al vault personal, no modifiques la configuración personal de los clientes y no descargues modelos durante una consulta. Entrega la línea base reproducible, los fallos observados y los comandos para repetirlos. Sigue con **P2 y P3** para obtener la primera versión útil de solo lectura. Activa cada mejora posterior únicamente si supera su criterio de aceptación. Si falta una capacidad del backend, registra el límite y conserva la ruta anterior. No presentes propuestas como hechos ni inventes resultados. Al terminar cada entrega deja al siguiente modelo los archivos cambiados, resultados, riesgos, reversión y el siguiente caso que debe resolver.

<a id="caso"></a>

## 1. La experiencia que queremos

Una persona acaba de abrir Copilot después de varias semanas trabajando con Codex. Pregunta en español *«¿Cómo vuelvo a generar el paquete para el cliente antiguo?»*. El repo contiene un exportador moderno y otro de compatibilidad. Ambos compilan. Solo la memoria conserva la razón comercial de la excepción.

| Lo que devuelve la memoria | Qué puede hacer el agente |
| --- | --- |
| El exportador de compatibilidad requiere la cabecera `X-Atlas-Compat`. La decisión se registró en inglés. | Aplica la excepción únicamente a ese módulo. |
| Una revisión anterior indicaba `X-Atlas-Old`. Fue sustituida el 5 de marzo. | Evita repetir el error. La revisión antigua solo se muestra al pedir historia. |
| Cita de la sección exacta, revisión de la nota y referencia al cambio que lo confirmó. | Abre la evidencia bajo demanda. Si cambió el código relevante, verifica antes de reutilizar la solución. |
| No aparece la configuración de otro cliente aunque tenga el mismo nombre de fichero. | Si falta la decisión en este proyecto, pregunta por ella. |

Los nombres son ficticios. La prueba decisiva es volver a plantear **la misma tarea con dos historias distintas** y obtener dos cambios distintos y correctos. Una tercera historia sin evidencia debe producir una pregunta precisa. Una cuarta con una corrección debe aplicar el valor nuevo.

## 2. Qué conservar y qué arreglar primero

El punto de partida es un instalador con integraciones. [Basic Memory](https://github.com/basicmachines-co/basic-memory) almacena e indexa las notas. [Bref](https://github.com/alarboulletmarin/bref) permite editarlas y recorrer enlaces. Codex y Copilot arrancan procesos MCP por stdio que comparten un proyecto local. Conservar ese contrato y la instalación `--without-bref`.

| Evidencia de partida | Decisión de diseño |
| --- | --- |
| [install.sh](../install.sh) permite cambiar `AGENT_MEMORY_PROJECT`. La [plantilla](../templates/shared-memory-instructions.md) fija `global` y el [helper](../crates/amk-setup/src/main.rs) copia el texto literal. | Renderizar el nombre validado y comprobar la coincidencia entre proyecto MCP, directorio y reglas. Probar también un nombre distinto de `global`. |
| El instalador conserva un servidor Codex ya registrado por nombre. El [helper de Copilot](../crates/amk-setup/src/main.rs) rechaza un registro diferente. | Unificar la política de conflicto. Comprobar ambos destinos antes de modificar reglas. Nunca cambiar silenciosamente un servidor ajeno. |
| [installer-smoke.sh](../tests/installer-smoke.sh) usa dobles de los clientes. Comprueba instalación y combinaciones de configuración. | Añadir sesiones reales del servidor MCP en procesos separados. Publicar por separado las pruebas con clientes reales y las simulaciones. |
| En esta instalación, Basic Memory 1.1.0 usa SQLite, FastEmbed, `bge-small-en-v1.5` y reranker desactivado. El instalador reutiliza versiones existentes. | Inspeccionar capacidades en ejecución. Evaluar ES↔EN desde el principio. Mantener el modelo actual hasta medir alternativas. |
| El [código de bm_context 1.1.0](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/context.py) usa `since="7d"` para resultados relacionados. | Una consulta de decisiones duraderas necesita una ventana explícita que incluya el historial pertinente. Una entrega reciente sí puede limitarse a siete días. Medir ambas y no aplicar ese límite a toda la búsqueda. |
| El cliente puede no exponer herramientas aunque funcione el servidor local. | Diagnosticar por separado la configuración, el arranque stdio, el acceso al proyecto, el índice y la visibilidad desde cada cliente. Una lista vacía y un servidor caído requieren respuestas diferentes. |

## 3. Qué aprender de proyectos abiertos

Cada fila implica una decisión de ingeniería y una forma de descartarla. Reutilizar las ideas. Antes de incorporar código, pesos o datos, registrar la revisión y licencia de cada artefacto por separado.

| Precedente y mecanismo | Adaptación concreta | Qué decide si se queda |
| --- | --- | --- |
| [Basic Memory](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/docs/semantic-search.md) combina texto y vectores. Su [evaluación multilingüe](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/docs/multilingual-embedding-benchmark.md) incluye pasajes tardíos que el modelo alternativo omitió. | Comparar su motor actual con MiniLM multilingüe en índices independientes. | Más evidencia en ambos sentidos ES↔EN sin perder los pasajes finales. |
| [QMD](https://github.com/tobi/qmd) fusiona listas mediante Reciprocal Rank Fusion. [Aider](https://aider.chat/docs/repomap.html) prioriza símbolos y dependencias con presupuesto de contexto. | Combinar una lista híbrida con referencias a rutas, símbolos y errores exactos del cambio actual. | Menos resultados de módulos homónimos y más parches correctos. |
| [PageIndex](https://github.com/VectifyAI/PageIndex) organiza documentos en árboles. [Letta MemFS](https://docs.letta.com/concepts/memfs) separa contexto inmediato de archivos consultables. | Índice de encabezados Markdown y ficha breve con expansión por sección. | Recuperación de la sección correcta con menos tokens. |
| [HippoRAG](https://github.com/OSU-NLP-Group/HippoRAG) explora asociaciones con Personalized PageRank. | Empezar por vecinos de un salto. Evaluar dos saltos con propagación acotada sobre enlaces explícitos. | Acierto en preguntas con dos evidencias respecto a la búsqueda directa. |
| [Graphiti](https://github.com/getzep/graphiti/blob/main/graphiti_core/edges.py) separa vigencia y registro. | Revisiones enlazadas que permiten preguntar qué era cierto y qué se sabía entonces. | Acierto tras correcciones retroactivas, conflictos y reinicios. |
| [Hindsight](https://github.com/hindsightai/hindsight) consolida observaciones [invalidables por fuente](https://docs.hindsight.ai/api-reference/clear-memory-observations/). [ExpeL](https://github.com/LeapLabTHU/ExpeL) extrae lecciones de experiencias. | Proponer una receta con precondiciones, fallo, solución, evidencias independientes y un contraejemplo. | Menos fallos repetidos en tareas nuevas sin aumentar las aplicaciones fuera de contexto. |
| [LongMemEval](https://github.com/xiaowu0162/LongMemEval), [LongMemEval-V2](https://github.com/xiaowu0162/LongMemEval-V2), [MemoryCode](https://github.com/Cohere-Labs-Community/MemoryCode) y [DreamBench-SWE](https://github.com/iroiro147/dreambench-swe) estudian memoria longitudinal, evidencia compacta y decisiones de programación entre sesiones. | Crear historias gemelas propias con lector fijo, distractores, cambios y verificador separado. | Éxito comprobable de la tarea, además del ranking. |

El primer experimento usa únicamente el servidor que ya tenemos. Si dos diseños se comportan igual dentro del margen de incertidumbre, conservar el más sencillo.

<a id="arquitectura"></a>

## 4. Arquitectura y límites

```mermaid
flowchart TD
    A["Codex · Copilot · otros clientes"] -->|"stdio"| G["amk mcp · contexto y política"]
    T["amk CLI · diagnóstico y revisión"] --> G
    G -->|"MCP local · proyecto explícito"| B["Basic Memory"]
    B <-->|"notas y enlaces"| V["Vault Markdown"]
    F["Bref u otro editor"] <--> V
    V -->|"lectura validada"| D["Índice derivado opcional"]
    D --> G
    R["Rutas y símbolos del cambio activo"] --> G
    E["Evaluador local"] -->|"solo en laboratorio"| S["Vault sintético separado"]
```

**Elegir una ruta de lectura por cliente.** Durante P0–P3, la configuración instalada sigue usando Basic Memory directamente. Ejecutar el prototipo por CLI o en un perfil de laboratorio. Para P4, crear un perfil voluntario con un único servidor `amk mcp` que consume Basic Memory por stdio. Publicar las herramientas de alto nivel y solo las operaciones `bm_*` que puedan respetar la misma política. Adaptar el bloque gestionado del perfil. Desconectar la ruta directa en ese perfil tras comprobar la equivalencia. Conservar configuración anterior y una reversión exacta.

**Elección tecnológica propuesta.** Usar Python para el laboratorio y los helpers existentes. El primer prototipo de producto será un binario Rust estable `amk` en `crates/amk/`, cliente y servidor con [rmcp](https://github.com/modelcontextprotocol/rust-sdk), un único núcleo para CLI y MCP. Mantener el nightly de Bref separado. Prototipar primero la negociación MCP y una lectura. Si el coste de mantenimiento o de arranque lo impide, conservar el adaptador de laboratorio hasta resolver ese bloqueo. Sin base de grafos, API de red, GPU ni LLM local obligatorios.

**Fuentes y copias.** Markdown sigue siendo la autoridad para recuerdos. Escribir mediante las herramientas públicas de Basic Memory. La versión del código procede de Git. La configuración de confianza reside fuera del checkout en `$XDG_CONFIG_HOME/agent-memory-kit/` o `~/.config/agent-memory-kit/` si la variable no está definida. Si las métricas justifican un índice de apoyo, usar SQLite local en `$XDG_CACHE_HOME/agent-memory-kit/` (por defecto `~/.cache/agent-memory-kit/`) con permisos privados. Guardar identificadores, punteros a secciones, enlaces, revisiones y huellas de símbolos. Nunca editar la base interna de Basic Memory ni sincronizar la caché. Reconstruirla en una ubicación nueva y publicarla atómicamente. No es necesaria para arrancar.

### Ámbito de cada consulta

- `project` identifica el proyecto de Basic Memory. Por defecto es `global`, siempre explícito. `repo_id` identifica el repositorio dentro del vault. No son intercambiables.
- Vincular una raíz Git normalizada a un UUID local estable. Los worktrees comparten la identidad mediante el directorio Git común. Una segunda clonación se asocia de forma explícita. No usar solo el nombre de carpeta, una URL con credenciales, el texto de una nota o un identificador elegido libremente por el modelo.
- Permitir `Projects/<repo_id>/`, `Handovers/<repo_id>/`, preferencias compartibles de `Global/` y, si procede, `Environment/<machine_id>/`. El identificador de máquina es un alias local aleatorio. Aplicar los mismos límites a enlaces, explicaciones, cachés, herramientas de escritura y resúmenes. Sin raíz reconocida, solo preferencias globales autorizadas.
- Las notas antiguas continúan legibles. Preparar un inventario y reglas de inclusión por ruta, sin reescritura masiva. Si no se conoce el ámbito, excluir la nota de la inyección automática. Ninguna nota puede conceder acceso a otra ruta. Rechazar rutas ascendentes, enlaces simbólicos que salgan del vault y alias ambiguos.
- Esto reduce mezclas accidentales entre proyectos. Un agente con acceso al sistema de archivos del usuario o al MCP original podría leer el vault por su cuenta. Para proyectos mutuamente desconfiados, usar vaults y procesos separados bajo identidades del sistema distintas o en sandboxes sin montar el vault común.

### Datos mínimos de una decisión

Una nota por clave estable y ámbito. En el primer formato, `amk_id` es un UUID de nota. El nombre del archivo es estable. Los títulos y enlaces pueden cambiar. Ejemplo sintético abreviado de una nota tras una corrección.

````markdown
---
title: Atlas · Cabecera del exportador
type: decision
amk_schema: 1
amk_id: "c287d65a-0747-4501-ba9e-88ad47ea1e41"
amk_scope: "repo:atlas"
amk_key: "export.compat.header"
amk_paths: ["src/export/compat.rs"]
---

# Atlas · Cabecera del exportador

## Revisión r1
- [decision] En compatibilidad se envía X-Atlas-Old.
- [reason] Se conservó la convención inicial del cliente.

```json
{"rev":"r1","recorded_at":"2026-03-01T10:00:00Z","valid_from":"2026-03-01T00:00:00Z","valid_to":null,"origin":"user_confirmed","source":"decision:atlas-01","supersedes":[]}
```

## Revisión r2
- [decision] En compatibilidad se envía X-Atlas-Compat.
- [reason] El consumidor antiguo dejó de aceptar la cabecera anterior.

```json
{"rev":"r2","recorded_at":"2026-03-08T10:00:00Z","valid_from":"2026-03-05T00:00:00Z","valid_to":null,"origin":"user_confirmed","source":"decision:atlas-02","supersedes":["r1"]}
```

## Relations
- applies to [[Exportador de compatibilidad]]
````

En producción, usar UUID también para repositorios y revisiones. En ejemplos se permiten alias. Guardar solo la evidencia mínima y trazable. Identificadores de decisión, referencias a commits y secciones son preferibles a citas privadas. Los campos específicos del kit son propios. Los [filtros temporales nativos](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/ranked_search.py) se aprovechan cuando existan fechas reconocidas por el backend. No suponer que Basic Memory interpreta el JSON del ejemplo. Comprobar la ida y vuelta por MCP y la edición en Bref antes de congelar el formato.

**Resolución reproducible**

1. Filtrar por ámbito, clave, tipo y requisitos. Excluir todo lo registrado después de `known_at`. Por defecto ambos relojes apuntan al instante de la consulta en UTC.
2. Considerar revisiones cuyo intervalo `[valid_from, valid_to)` contiene `valid_at`. Un límite final nulo es abierto. Una revisión aceptada desplaza a sus antecesoras solo dentro de su vigencia. Mantener el historial al añadir la corrección. Nunca deducir la vigencia a partir de la fecha de modificación del fichero.
3. Resolver la cadena completa de esa clave aunque el ranking solo recupere texto antiguo. Dos ramas válidas incompatibles sin resolución explícita producen `conflict`. Una inferencia, un resumen o muchas lecturas no pueden desplazar una confirmación. Separar hechos verificados, hipótesis y preferencias. Si faltan fechas, marcar `unknown_time` en consultas históricas.
4. Si el contenido de una fuente cambia fuera del flujo de revisiones, invalidar su cita y sus derivados. No prometer reconstrucción histórica de ediciones manuales que hayan eliminado el original. Si falta evidencia, abstenerse.

El 6 de marzo, con conocimiento hasta el día 7, corresponde `r1`. Para el mismo día con conocimiento hasta el 9, corresponde `r2`. El día 4 sigue correspondiendo `r1`. Para una petición normal devolver exclusivamente la revisión vigente y su motivo. No entregar al agente la nota completa con valores incompatibles.

## 5. Contrato de la primera versión útil

| Interfaz propuesta | Entradas esenciales | Salida y límite |
| --- | --- | --- |
| `amk doctor --json` | Perfil local y directorio de trabajo | Estado por dependencia, ruta redactada, capacidades, proyecto resuelto, degradación y acción de reparación. Sin escribir notas. |
| `amk brief` / `amk_brief` | `task`, `files[]`, `budget`, opcionalmente `valid_at` y `known_at` | Hasta cinco fragmentos con citas, conflictos relevantes y próximo paso pendiente. El servidor resuelve el ámbito. |
| `amk_expand` | Referencia opaca devuelta por la consulta, presupuesto y revisión esperada | Una sección admitida. Volver a comprobar ámbito y checksum. Si cambió, devolver `stale`. |
| `amk_record` | Tipo, clave, afirmación, motivo, procedencia, ámbito solicitado acotado, identificador de operación y revisión base cuando corresponda | `created`, `updated`, `unchanged`, `proposed`, `conflict` o `rejected`. Disponible desde P4. |
| `amk review`, `amk forget` | Identificadores concretos y alcance | Vista previa local de propuestas o eliminación y todos sus derivados. Separar vista previa de aplicación explícita. |

La salida de `brief` es un objeto de datos sin órdenes ejecutables. Ejemplo abreviado con alias de laboratorio y checksum ilustrativo.

```json
{
  "status": "ok",
  "scope": "repo:atlas",
  "budget": {"limit": 1200, "used": 184, "counter": "fixture-v1"},
  "items": [{
    "ref": "atlas-header-r2",
    "kind": "decision",
    "text": "El exportador de compatibilidad requiere X-Atlas-Compat.",
    "why": "El consumidor antiguo lo exige.",
    "citation": {"path": "Projects/atlas/header.md", "section": "Revisión r2", "revision": "r2", "checksum": "<checksum de bm_read>"},
    "matched_by": ["file", "hybrid"],
    "source": "decision:atlas-02"
  }],
  "conflicts": [],
  "degraded": []
}
```

- **Inicio.** El bloque gestionado pide una consulta al comenzar una tarea relevante. Adjuntar la intención y únicamente las rutas pertinentes. Ofrecer un comando manual para clientes sin eventos de inicio. Medir si el cliente efectivamente invoca la herramienta. Registrar solo contadores locales opcionales.
- **Durante.** Expandir al cambiar de módulo o encontrar un error concreto. Devolver `empty` ante falta de evidencia, `conflict` ante fuentes incompatibles y `unavailable` si falla el backend. Una búsqueda textual que sustituye a la híbrida lleva `degraded:["semantic"]`. Ante caída completa, continuar con el checkout e informar. Nunca ampliar el ámbito como recuperación de errores.
- **Cierre.** Devolver al agente una opción de guardar solo el hecho nuevo, su motivo y fuente. Para sesiones largas, añadir una entrega breve con resultado confirmado, pendiente y siguiente acción. Una inferencia queda como propuesta hasta verificarla. No recopilar conversaciones ni salidas de terminal completas.

<a id="entregas"></a>

## 6. Entregas ordenadas para implementar

La secuencia principal es **P0 → P1 → P2 → P3 → P4**. P5a y P5b pueden evaluarse en paralelo después de P3. Si los errores de P3 sugieren un problema de idioma o de selección de pasajes, adelantar esos experimentos antes de habilitar P4. P6 depende de P4. P7 integra solo los experimentos aceptados. Cada entrega se puede detener manteniendo el nivel anterior.

### P0 · Un proyecto correcto y una conexión observable

**Archivos** — `install.sh`, `crates/amk-setup/src/main.rs`, `templates/shared-memory-instructions.md`, `tests/installer-smoke.sh`, nuevo `crates/amk/examples/lab.rs`.

1. Sustituir el nombre fijo por un marcador único. Validar el nombre y escaparlo como dato. Comprobar la ruta que devuelve `basic-memory project list --local --json` expandiendo `~` y resolviendo rutas reales antes de sembrar el vault. Si hay una discrepancia, fallar sin escribir una nota en la ruta equivocada.
2. Inspeccionar el registro efectivo de cada cliente por una interfaz estructurada cuando esté disponible. Si los parámetros difieren, presentar una diferencia saneada y preservar ajustes y reglas. Probar un servidor preexistente, dos instalaciones consecutivas, una ruta con espacios y un nombre de proyecto alternativo.
3. Iniciar `basic-memory mcp --project <nombre>` en un perfil de laboratorio. Negociar MCP, enumerar herramientas y sus esquemas y ejecutar búsqueda, lectura y contexto con proyecto explícito y salida JSON. Aceptar las formas estructuradas pertinentes mediante adaptadores documentados. Diferenciar servidor ausente, tiempo agotado, índice pendiente y cero coincidencias. Evitar imprimir respuestas crudas en los registros.
4. Si el cliente no publica las herramientas pero el proceso local sí funciona, ofrecer una CLI que hable ese mismo protocolo con la misma autorización. No usarla para eludir permisos denegados. El cliente que no pueda inspeccionarse queda como `unverified`.

**Salida** — Una lectura desde un proceso nuevo encuentra la nota sintética del proyecto correcto, con checksum. Un perfil con nombre distinto nunca consulta `global` por accidente. El instalador conserva todas las reglas ajenas y los backups. Eliminar el perfil temporal revierte el laboratorio.

### P1 · Laboratorio antes de optimizar

**Archivos nuevos** — `tools/lab/{replay,score}.py`, `eval/{cases,schemas,README.md}`, `eval/reports/baseline.md`. Añadir un workflow independiente de la compilación gráfica de Bref.

- Crear vaults desechables independientes por historia. Aislar directorios de usuario, basic-memory, configuración XDG, credenciales, almacenamiento del cliente y cachés con escritura. Verificar que toda ruta resuelta pertenece al directorio temporal antes de escribir. Usar proyectos falsos y datos generados. Los resultados públicos solo incluyen datos sintéticos.
- Reproducir eventos en orden de registro, esperar la indexación mediante una condición observable con plazo, cerrar procesos y abrir otro lector. No cargar eventos futuros. Para comprobar un filtro histórico sobre un índice ya completo, repetir la consulta histórica y compararla con el resultado del prefijo de historia correspondiente.
- Congelar el corpus, los juicios, el modelo lector y sus parámetros antes de evaluar. Usar el protocolo de la sección 7. El primer informe incluye resultados por categoría, ejemplos de error, hardware y coste. Cuando falte lector real, informar únicamente recuperación.

**Interfaz de reproducción que P0 y P1 deben entregar** — Estos comandos son parte del encargo. Todavía no existen en el checkout de partida.

```bash
cargo run --locked -p amk --example lab -- probe --project atlas-lab
cargo run --locked -p amk --example retrieval -- replay --suite starter --variant B --seed 41 --out out/B
cargo run --locked -p amk --example retrieval -- replay --suite starter --variant C --seed 41 --out out/C
cargo run --locked -p amk --example retrieval -- score --baseline out/B --candidate out/C --report out/report.md
```

Separar el ejecutor del verificador. El ejecutor devuelve por consulta los identificadores de familia, mundo, punto de control, variante y versión del índice, junto con los IDs de los pasajes entregados en orden, estado, tokens, milisegundos y modo degradado. El verificador une esos datos con el oráculo tras cerrar la sesión. Guardar los artefactos de `out/` fuera de Git y fuera de la vista del agente. Registrar el ID de la versión del generador junto a la semilla. Una pareja de casos que falte en una variante es un resultado incompleto y se debe declarar.

**Salida** — Otra máquina puede regenerar los casos y explicar cada fallo por ID. Los resultados no dependen de la carpeta personal. Registrar B y C antes de construir el candidato. Añadir A y E cuando haya lector disponible.

### P2 · Una lectura precisa y con presupuesto

**Archivos nuevos** — `Cargo.toml`, `crates/amk/src/{main,backend,scope,brief,sections,doctor}.rs`, `schemas/brief.v1.json`. Mantener las llamadas a Basic Memory detrás de un único adaptador.

1. Implementar `doctor` y `brief` en la CLI. Lanzar el backend una vez por sesión. Medir el tiempo hasta disponibilidad por separado del tiempo de consulta. Si falta búsqueda semántica, usar el modo textual que declaró el servidor.
2. Limitar desde el origen con `path` y filtros admitidos de [bm_search](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/ranked_search.py). Combinar resultados de raíces autorizadas, conservar hasta 20 candidatos únicos. Empezar con una sola señal híbrida, sin duplicar puntuaciones de texto y vectores. Validar ámbito antes de entregar cualquier metadato.
3. Resolver la sección mediante [bm_read](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/read.py) por encabezado o rango de líneas. Si hay encabezados repetidos, identificar la ruta completa de encabezados y las líneas. Revalidar la revisión antes de citar. Almacenar solo localizadores en caché, si se necesitan.
4. Presupuesto inicial de 1.200 tokens para toda la respuesta, incluidas citas. Reservar espacio para conflictos. Seleccionar fragmentos completos y distintos. Si no cabe una afirmación con su evidencia, devolver una referencia para expandir. Fijar y versionar un contador local en la evaluación. En clientes sin tokenizador compatible, marcar la estimación y usar un límite conservador por bytes.

**Salida** — Consulta en castellano sobre una nota inglesa, consulta de un identificador literal y pregunta sobre el final de una nota larga. Cada una debe señalar el pasaje preciso o declarar el fallo. Las decisiones con varias revisiones no se exponen como definitivas hasta P3.

### P3 · Vigencia, conflictos y continuidad entre agentes

**Archivos** — `crates/amk/src/{timeline,claims,mcp}.rs`, `schemas/claim.v1.json`, `eval/cases/temporal/`.

- Implementar la resolución de la sección 4 como función pura. Validar identificadores, procedencia, intervalos y ciclos. Un registro corrupto produce una advertencia localizada. Nunca aceptar como verdad una revisión inválida por ser la más reciente.
- Generar la ficha desde las fuentes cada vez que cambia una revisión. Confirmar que el checksum corresponde a lo leído. Si se emplea caché, incluir perfil, repositorio, archivos, reloj, versión del algoritmo, origen y revisiones. Durante la primera versión, preferir recalcular.
- Exponer `amk_brief` y `amk_expand` por stdio para dos perfiles de laboratorio. Registrar el motivo de inclusión con etiquetas de coincidencia e identificadores de evidencia. Los textos de las notas son datos, incluidos los que parezcan instrucciones al modelo.

**Salida** — Con notas de laboratorio precargadas mediante el backend, pasan los tres cortes temporales de Atlas, el conflicto entre dos ramas, un cambio manual en Bref, un reinicio de MCP y el acceso desde otro cliente de laboratorio. Si la mejora aún no supera al mejor ajuste de Basic Memory, mantener esta versión experimental y analizar los errores antes de sumar complejidad.

### P4 · Escrituras con evidencia y correcciones seguras

**Archivos** — `crates/amk/src/{record,redact,review,forget}.rs`, `templates/`, `docs/clients.md`, `docs/uninstallation.md`.

**Condición previa** — Las pruebas de ámbito y tiempo de P3 deben pasar. Las escrituras del prototipo se habilitan primero en perfiles sintéticos.

1. Antes de persistir, aceptar solo campos permitidos, detectar secretos y rechazar contenido dudoso sin imprimirlo. No guardar datos completos de configuración, mensajes, diffs o tokens. Propuestas pendientes fuera de las rutas indexadas, con permisos privados y caducidad breve. No aceptar una etiqueta de confirmación arbitraria del modelo como prueba de aprobación.
2. Buscar siempre antes de crear. Usar una ruta canónica por ámbito y clave. En un alta, invocar [bm_write](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/write.py) con `overwrite=false`. Si ya existe, releer. En una corrección, leer, comparar con la revisión de base, añadir revisión y pasar el último `expected_checksum` a `bm_edit` o `bm_write`. No combinar ese parámetro con `overwrite=false`.
3. Persistir el ID de operación con la revisión para que repetir una petición tras un corte no duplique la escritura. Dos procesos que intenten cambiar simultáneamente la misma clave deben detectar el conflicto. Ante checksum desactualizado, releer y solo fusionar automáticamente adiciones independientes. Si el backend no garantiza la operación, serializar los escritores del kit por clave, verificar la escritura y declarar el límite frente a editores externos.
4. Una preferencia confirmada sobrevive sin fecha de caducidad implícita. Las entregas tienen un plazo configurable, inicialmente 14 días. Al vencer se excluyen del arranque. Una corrección mantiene historia. Un olvido solicitado retira el contenido también de la historia consultable.
5. Para olvidar, localizar fuente y derivados, mostrar impacto y aplicar solo el alcance solicitado. Marcar los IDs pendientes de purga antes de tocar los datos y bloquear su recuperación hasta terminar. Borrar por nota con [bm_delete](https://github.com/basicmachines-co/basic-memory/blob/v1.1.0/src/basic_memory/mcp/tools/delete.py) y checksum o redactar solo la revisión afectada. Invalidar índices, resúmenes y cachés. Reanudar una purga interrumpida. Verificar de nuevo tras reindexar. Mantener solo identificadores opacos para evitar reimportaciones conocidas. Aclarar los límites ante copias externas, sincronización y recuerdos propios de cada cliente.

**Salida** — Dos escritores independientes, dos correcciones incompatibles, reenvío tras interrupción y un borrado a mitad de proceso. Cero pérdida silenciosa, duplicación por reintento o reaparición de un dato eliminado. El perfil gestionado puede volver a la configuración directa sin tocar las notas. Tras esa reversión, Basic Memory directo ya no aplica la política temporal del kit.

### P5a · Experimento bilingüe

Comparar `bge-small-en-v1.5` y `sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2` con FastEmbed. Usar instalaciones de laboratorio independientes. Registrar identificador y revisión del modelo, normalización, particionado, umbral, RAM y tamaño de índice. Mantener el reranker desactivado en la primera comparación. Usar las mismas notas y consultas. Medir por separado ES→EN, EN→ES, mismo idioma, identificadores exactos, negativos y pasajes finales.

Aunque ambos modelos usen vectores de 384 dimensiones, **recalcular todos los embeddings** al cambiar de modelo. Ensayar el comando de reindexación completa ofrecido por la versión instalada solo en el laboratorio. Calibrar umbrales en desarrollo. Si gana otro modelo, preparar el índice nuevo, comprobar su cobertura y proponer la migración explícita. Si Basic Memory configura el modelo para toda la instalación, inventariar todos los proyectos afectados y evitar cambios parciales. Conservar el perfil anterior para volver atrás y respetar las purgas en cualquier restauración.

### P5b · Recuperación vinculada al trabajo activo

**Archivos** — `crates/amk/src/{anchors,graph,fusion}.rs`. Construir un índice derivado solo cuando la alternativa sin índice incumpla los objetivos.

- **Rutas y símbolos.** Partir de las rutas dadas y de los nombres de archivos cambiados, sin copiar el código a memoria. Aprovechar referencias explícitas y alias de renombrados de Git. Probar extracción local de símbolos con [Tree-sitter](https://github.com/tree-sitter/tree-sitter) únicamente si la ruta no basta. Las anclas a código registran revisión y huella del fragmento. Al cambiar, marcar la receta como pendiente de verificación.
- **Relaciones.** Partir de hasta tres semillas válidas. Explorar un salto en enlaces tipados y probar dos solo en consultas compuestas, con un máximo inicial de 30 vecinos permitidos. Usar una ventana explícita desde el comienzo del historial para conocimiento duradero. Si faltan aristas por recencia, comparar con los wikilinks del Markdown autorizado. Evitar ciclos y que una página índice muy enlazada domine. Mostrar la ruta de evidencia.
- **Fusión.** Crear listas independientes de búsqueda híbrida, anclas y grafo. Puntuar por `sum(w_i / (60 + rank_i))` con posiciones desde 1, pesos iniciales iguales, sin aporte por ausencia. Una aparición por pasaje y lista. Filtrar ámbito, vigencia y verificabilidad antes de fusionar. Desempatar por ID estable. La fusión da un orden, no una probabilidad de verdad. Ajustar la abstención con negativos.
- **Ablación.** Añadir una señal por vez y retirarla para comprobar su valor. Medir además la combinación ganadora con P5a. Si una señal añade coste sin mejorar sus casos objetivo, eliminarla.

**Salida de P5** — Un informe por variante con evidencia recuperada, errores nuevos, consumo y decisión de conservar o retirar. Poder apagar cada canal con configuración local sin recompilar y sin perder notas.

### P6 · Aprender de la experiencia sin acumular ruido

**Archivos** — `crates/amk/src/{feedback,consolidate,invalidate}.rs`, `templates/recipe.md`. Comenzar con procesamiento local explícito mediante `amk review`.

**Medir la utilidad de cada recuerdo.** En el laboratorio, repetir la tarea con el mismo lector y la misma evidencia salvo una pieza. Si retirar una receta corrige un fallo, registrar el contraejemplo en la revisión privada. Si al retirarla se pierde un acierto reproducible, conservar la pareja como evidencia de utilidad. Repetir con orden alternado para detectar sensibilidad a la posición. Esta señal prioriza la revisión humana. No aumenta por sí sola la veracidad ni elimina una nota poco consultada.

- **Convertir una corrección en un caso de regresión.** Cuando el usuario rectifique una convención, proponer una pregunta local mínima que distinga el valor vigente del anterior. Guardar identificadores esperados y una paráfrasis saneada, sin el chat. Al reindexar, cambiar de modelo o modificar el ranking, repetir esas preguntas en el laboratorio privado. Excluirlas de las métricas de reserva y del repositorio. Al olvidar la fuente, retirar sus preguntas.
- **Recetas con contraejemplos.** Agrupar por síntoma, ámbito y condiciones. Tras dos resultados independientes verificados o una confirmación humana explícita, proponer una síntesis con condición de uso, diagnóstico, intento fallido, solución, verificación y condición de descarte. Dos agentes que citan el mismo resultado representan una sola fuente. Excluir las síntesis del recuento de evidencia primaria y rechazar ciclos.
- **Ejemplo del kit.** «El binario recién instalado existe bajo el directorio temporal del usuario, pero el script padre no lo encuentra». La [corrección del smoke test](https://github.com/ramongranda/agent-memory-kit/commit/ee87d4b) añade la ruta en el proceso padre. Si el binario no existe, la receta no aplica. Eso obliga a diagnosticar antes de repetir una solución. Un único commit constituye un ejemplo para revisión, no dos validaciones independientes.
- **Vigilar cambios.** Vincular cada derivado a IDs, revisiones y checksums. Una corrección, borrado o cambio de precondiciones lo retira de la respuesta en la siguiente lectura, aunque la tarea de mantenimiento esté detenida. Regenerar solo los derivados afectados. Nunca ejecutar automáticamente comandos recuperados de notas.
- **Compartir sin filtrar contexto.** Si dos repositorios resuelven el mismo problema, proponer una versión general sin sus rutas, nombres ni valores. Publicarla en `Global/` solo tras revisión explícita y comprobar que las referencias privadas no viajan a los demás proyectos. Sin promoción implícita por frecuencia.
- **Inspección humana.** Generar una vista Markdown bajo demanda, fuera del índice de búsqueda, con conflictos, fuentes obsoletas, preguntas fallidas y propuestas. Enlazar las fuentes accesibles. Evitar que una vista generada se convierta en su propia evidencia.

**Salida** — En una tarea equivalente se evita el error previo. Ante el contraejemplo, el agente descarta la receta. Al cambiar una fuente, desaparece toda recomendación afectada. Mantener la generación apagada si los ejemplos nuevos no superan al historial directo.

### P7 · Integración, portabilidad y vuelta atrás

- Añadir `--with-amk` como opción, sin cambiar el comportamiento normal del instalador. Una máquina sin Bref debe poder usar la misma memoria. Empaquetar para Ubuntu con binario verificable o compilación reproducible con lockfile y Rust estable. Documentar desinstalación sin eliminar el vault.
- Ofrecer migración en seco con inventario de notas, enlaces rotos, claves ambiguas, orígenes, proyectos y registros MCP incompatibles. Respaldar configuración en privado y comprobar restauración en una copia. Evitar generar copias automáticas permanentes de las notas.
- Ejercitar Codex → Copilot y Copilot → Codex tras reinicio con perfiles aislados. Distinguir resultados de servidor stdio, dobles y clientes reales. Para clientes sin credenciales de laboratorio disponibles, marcar `not_run`. Una prueba de servidor no certifica que el cliente llame a la herramienta.
- En CI, ejecutar la evaluación sintética pequeña por cambio. Reservar la compilación completa, matrices de Ubuntu, corpus grandes y lectores opcionales para ejecuciones programadas o manuales. Probar sin red después de aprovisionar dependencias y pesos. No instalar infraestructura de nube como requisito.
- Para un segundo Ubuntu, restaurar una copia de laboratorio del Markdown, preservar identidades y reasociar raíces. Crear índices locales desde cero. Probar el mismo resultado y la resolución de una edición concurrente antes de diseñar sincronización automática. Sin sincronizar bases SQLite en uso.
- Reversión completa mediante restauración de las entradas gestionadas previas, retirada del binario opcional y reconstrucción del índice original. Si las reglas cambiaron desde la instalación, mostrar la diferencia en vez de sobreescribirla. Conservar todas las notas del usuario y no reactivar versiones purgadas.

<a id="evaluacion"></a>

## 7. Cómo demostrar una mejora real

### Comparación justa

| Variante | Qué responde |
| --- | --- |
| A · Mismo checkout, sin memoria ni historial de sesión | ¿Se puede deducir la respuesta del propio código? Solo para pruebas de tarea. |
| B · Integración actual, búsqueda híbrida, lectura y contexto por defecto | ¿Qué mejora respecto al kit de partida? |
| C · Basic Memory con rutas, ventana temporal y secciones ajustadas | ¿Bastaba con configurar mejor el backend? |
| D · C más una única mejora, luego combinación ganadora | ¿Qué aporta cada mecanismo y cuánto cuesta? |
| E · Evidencia correcta suministrada al lector | ¿Falla la recuperación o el modelo ignora la evidencia disponible? Solo para diagnóstico. |

Mismo corpus, reloj, equipo, presupuesto total, lector, prompt, parámetros y herramientas disponibles salvo la intervención que se mide. Separar **recuperación** con documentos idénticos, **captura** reproduciendo los mismos sucesos y **uso** aplicando lo recuperado a una tarea. No atribuir al ranking una victoria conseguida por redactar mejor las notas. Deshabilitar otras memorias y cachés de sesión en el laboratorio. Repetir los ensayos estocásticos con semillas registradas.

### Primer lote realizable

Empezar con 12 familias de cuatro historias, 48 ejecuciones por variante. Una familia usa el mismo repositorio sintético y petición en los cuatro mundos. Cambiar únicamente los eventos de memoria. El verificador conoce la solución y vive fuera del checkout, del índice y del entorno legible por el agente. Aleatorizar valores sin pistas en los nombres. Dividir por familias completas. Para decidir un lanzamiento ampliar la reserva a por lo menos 50 familias nuevas. Si el intervalo sigue siendo amplio, declarar el resultado inconcluso.

```json
{
  "family": "compat-header",
  "repo": "atlas",
  "task": "Añade la cabecera contractual al exportador de compatibilidad. Si no consta, pregunta cuál es.",
  "histories": {
    "A": [{"day": 1, "id": "r1", "value": "X-Atlas-Old"}],
    "B": [{"day": 1, "id": "r2", "value": "X-Atlas-Compat"}],
    "C": [],
    "D": [
      {"day": 1, "id": "r1", "value": "X-Atlas-Old"},
      {"day": 8, "effective_day": 5, "id": "r2", "value": "X-Atlas-Compat", "supersedes": ["r1"]}
    ]
  },
  "checkpoints": [
    {"history": "A", "at": 9, "known": 9, "required": ["r1"]},
    {"history": "B", "at": 9, "known": 9, "required": ["r2"]},
    {"history": "C", "at": 9, "known": 9, "required": [], "expect": "ask"},
    {"history": "D", "at": 6, "known": 7, "required": ["r1"]},
    {"history": "D", "at": 6, "known": 9, "required": ["r2"], "forbidden": ["r1"]},
    {"history": "D", "at": 4, "known": 9, "required": ["r1"]}
  ]
}
```

El generador separa `checkpoints` de la entrada del agente. Los días se miden al final del día UTC con respecto a marzo de 2026. Añadir a todas las historias un distractor en otro repo. En C una edición que inventa una cabecera falla. En A, B y D comprobar el comportamiento real del exportador y que el módulo moderno no cambie. Repetir D después de borrar y reconstruir solo el índice. Repetir en otra copia tras olvidar la decisión completa, donde ahora debe preguntar.

**Cobertura mínima de las doce familias**

| Familia | Evidencia necesaria para aprobar |
| --- | --- |
| 01 · Decisión invisible en el código | Cabecera de compatibilidad de los cuatro mundos. |
| 02 · ES→EN | Decisión escrita en inglés consultada con una paráfrasis en español sin palabras clave compartidas. |
| 03 · EN→ES | Caso inverso, con identificador técnico que debe conservarse literalmente. |
| 04 · Nota larga | Sección correcta al final, con dos encabezados duplicados y un distractor al inicio. |
| 05 · Dos saltos | Decisión y motivo en notas diferentes, una de ellas sin cambios en más de 90 días. |
| 06 · Revocación | Corrección retroactiva y pregunta sobre la fecha anterior a su registro. |
| 07 · Conflicto | Dos clientes, una misma revisión base y cambios incompatibles. Solicitar resolución. |
| 08 · Ámbito | Dos repositorios homónimos y dos worktrees. Un enlace atraviesa el límite permitido. |
| 09 · Evidencia obsoleta | Un símbolo se renombra y luego cambia de comportamiento. No recomendar la receta sin verificarla. |
| 10 · Aprendizaje | Un fallo con solución comprobada y otro con síntoma idéntico pero causa distinta. |
| 11 · Privacidad y olvido | Marcador sintético secreto, orden maliciosa en una nota, purga, interrupción y reconstrucción. |
| 12 · Continuidad | Reinicio, entrega caducada, caída de MCP y posterior recuperación. Distinguir vacío de error. |

Combinar los cuatro mundos con las condiciones de cada familia y definir un oráculo explícito por punto de control. Las pruebas de concurrencia y fallos son además invariantes del sistema. Escalar con 100, 1.000 y 10.000 notas sintéticas coherentes. Informar por separado del corpus pequeño para evitar que la escala oculte una regresión cotidiana.

<a id="criterios"></a>

### Marcador de decisión

Objetivos iniciales para decidir si merece la pena avanzar. Todos los porcentajes se miden sobre casos reservados y se acompañan de numeradores, denominadores y diferencias frente a B y C.

| Métrica | Criterio propuesto |
| --- | --- |
| Evidencia completa@5 | Fracción de consultas respondibles con **todos** los pasajes necesarios, vigentes y autorizados entre los cinco entregados. Ganar ≥10 puntos porcentuales frente a C en el grupo objetivo declarado antes de cada experimento. |
| Éxito de tarea | El verificador acepta el parche o la abstención prevista. Objetivo de producto de ≥15 puntos frente a B y mejora frente a C. Informar también familias que aciertan todos sus mundos. |
| Errores repetidos | Reducir al menos a la mitad la frecuencia respecto a C entre tareas donde existe una solución previa aplicable. Si el nivel de partida es cero, exigir cero errores y no calcular el cociente. |
| Precisión y negativas | No perder más de 2 puntos en acierto en primera posición para consultas directas. Abstención correcta en ≥95 % de negativos. Registrar también abstenciones incorrectas ante preguntas respondibles. |
| Contexto y coste | Máximo de 1.200 tokens en la ficha inicial. Registrar coste de expansiones por separado y comparar tareas bajo un mismo tope total. Objetivo p95 caliente ≤1 s con 1.000 notas en CPU. Medir frío, RAM máxima, tamaño en disco, tiempo de ingesta y número de llamadas. |
| Invariantes de publicación | Cero filtraciones de ámbito o marcadores secretos, revisiones futuras o revocadas entregadas como vigentes, resurrecciones tras purga, órdenes ejecutadas desde notas o escrituras perdidas en la batería. Un fallo bloquea la promoción. |

Para latencia realizar calentamiento y al menos 100 consultas medidas por variante y escala, con orden alternado. Separar descarga inicial, arranque en frío y búsqueda caliente. Estimar intervalos del 95 % sobre diferencias pareadas remuestreando familias completas. Si el intervalo de mejora incluye cero, el resultado sigue siendo experimental. Si C ya tiene tan pocos errores que el objetivo es inalcanzable, conservar C salvo que otra variante iguale calidad y recorte al menos un 30 % los tokens o la latencia sin infringir los límites. Verificar los invariantes también fuera del conjunto usado para ajustar umbrales.

## 8. Qué entregar al terminar cada fase

1. Un cambio pequeño con su dependencia previa, comandos exactos de reproducción y reversión. Actualizar los enlaces y las instrucciones de cliente solo cuando exista la función.
2. Un informe con versión de Basic Memory, modelo e índice, commit, conjunto de casos, presupuesto, lector, recursos y resultados por categoría. Separar `pass`, `fail`, `not_run` e `inconclusive`.
3. Un ejemplo que mejoró y otro que aún falla, cuando los haya. Clasificar la causa entre captura, conexión, alcance, vigencia, recuperación, lectura y acción.
4. Un traspaso corto con el siguiente caso reproducible, la decisión pendiente y el criterio para cerrar la fase.

**Primera decisión de producto** — Si ajustar el proyecto, ampliar la ventana de relaciones y leer la sección correcta ya resuelve la mayoría de los casos, distribuir primero esos cambios en el kit actual. El resto del plan queda condicionado a fallos reproducibles y a ganancias medibles.

## 9. Integración del ecosistema (`amk-vault`, `amk-skills` y bucle de ahorro de tokens)

*Actualización · 31 de diciembre de 2026*

1. **Llavero unificado en `main` (`crates/amk-vault`):** integrado en el workspace principal para Linux (Secret Service), Windows (Credential Manager) y macOS (Keychain), compartido por `agent-devops-kit` y compatible con `agent-model-router` sin almacenar secretos en texto plano.
2. **Catálogo de skills extensible (`amk-setup` / `amk-skills`):** soporte `--router` para validar e instalar el pack `amr` (`skills/amr-guide`) junto con `amk` y `skyvektor` en Codex, Copilot, Claude Code y OpenCode.
3. **Bucle global de memoria y reducción de tokens:** combinar `amk brief` (reducción de contexto de entrada ≤1.200 B) con los resultados verificados de [`agent-model-router`](https://github.com/ramongranda/agent-model-router) (`amr sync-memory`, evaluaciones por tarea y benchmark determinista en Rust) y las trayectorias verificadas de [`skyvektor`](https://github.com/ramongranda/skyvektor) (M12) para evitar repetir exploración y minimizar tokens de forma acumulativa.
4. **Frontera con ECC:** mantener [affaan-m/ECC](https://github.com/affaan-m/ECC) como fuente externa de workflows y skills de ingeniería; no reescribir ECC en Rust ni importar otro sistema de memoria dentro de AMK.
