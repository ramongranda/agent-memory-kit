//! Native adapters loaded only by the optional CPython benchmark processes.
use pyo3::{
    exceptions::{PyRuntimeError, PyValueError},
    prelude::*,
    types::{PyDict, PyModule},
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Write},
    time::Instant,
};

fn send(value: &Value) -> PyResult<()> {
    let mut output = io::stdout().lock();
    writeln!(output, "{value}")?;
    Ok(output.flush()?)
}
fn receive() -> PyResult<Option<Value>> {
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Ok(None);
    }
    serde_json::from_str(&line)
        .map(Some)
        .map_err(|e| PyValueError::new_err(e.to_string()))
}
fn to_python<'py>(py: Python<'py>, value: &Value) -> PyResult<Bound<'py, PyAny>> {
    py.import("json")?
        .call_method1("loads", (value.to_string(),))
}
fn from_python(value: &Bound<'_, PyAny>) -> PyResult<Value> {
    let s: String = value
        .py()
        .import("json")?
        .call_method1("dumps", (value,))?
        .extract()?;
    serde_json::from_str(&s).map_err(|e| PyValueError::new_err(e.to_string()))
}
#[pyfunction(signature=(tool,**args))]
fn backend_call<'py>(
    py: Python<'py>,
    tool: &str,
    args: Option<&Bound<'py, PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let args = match args {
        Some(args) => from_python(args)?,
        None => json!({}),
    };
    send(&json!({"tool":tool,"args":args}))?;
    let response =
        receive()?.ok_or_else(|| PyRuntimeError::new_err("backend connection closed"))?;
    let result = response
        .get("result")
        .ok_or_else(|| PyRuntimeError::new_err("evaluation backend rejected the call"))?;
    let future = py
        .import("asyncio")?
        .call_method0("get_running_loop")?
        .call_method0("create_future")?;
    future.call_method1("set_result", (to_python(py, result)?,))?;
    Ok(future)
}
#[pyfunction]
fn historical(py: Python<'_>) -> PyResult<()> {
    let memory = py.import("runtime")?.getattr("Memory")?;
    let runner = py.import("asyncio")?.getattr("Runner")?.call0()?;
    let call = wrap_pyfunction!(backend_call, py)?;
    {
        let mut out = io::stdout().lock();
        writeln!(out, "ready")?;
        out.flush()?;
    }
    while let Some(request) = receive()? {
        let mem = memory.call1((to_python(py, &request["profile"])?,))?;
        mem.setattr("active_session", &call)?;
        let args = to_python(py, &request["args"])?;
        let coro = mem
            .getattr("brief")?
            .call((), Some(args.cast::<PyDict>()?))?;
        let packet = runner.call_method1("run", (coro,))?;
        send(&json!({"result":from_python(&packet)?}))?;
    }
    runner.call_method0("close")?;
    Ok(())
}

#[pyclass]
struct Spans {
    phases: HashMap<usize, &'static str>,
    starts: HashMap<usize, Instant>,
    output: File,
}
#[pymethods]
impl Spans {
    fn start(&mut self, py: Python<'_>, _code: &Bound<'_, PyAny>, _offset: usize) -> PyResult<()> {
        let frame = py.import("sys")?.call_method0("_getframe")?;
        self.starts.insert(frame.as_ptr() as usize, Instant::now());
        Ok(())
    }
    fn finish(
        &mut self,
        py: Python<'_>,
        code: &Bound<'_, PyAny>,
        _offset: usize,
        _value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let Some(phase) = self.phases.get(&(code.as_ptr() as usize)) else {
            return Ok(());
        };
        let frame = py.import("sys")?.call_method0("_getframe")?;
        if let Some(start) = self.starts.remove(&(frame.as_ptr() as usize)) {
            let ms = (start.elapsed().as_secs_f64() * 100000.).round() / 100.;
            writeln!(self.output, "{}", json!({"phase":phase,"ms":ms}))?;
            self.output.flush()?;
        }
        Ok(())
    }
}
#[pyfunction]
fn trace(py: Python<'_>) -> PyResult<()> {
    let ranked = py.import("basic_memory.mcp.tools.ranked_search")?;
    let codes = [
        (
            ranked
                .getattr("SearchClient")?
                .getattr("search")?
                .getattr("__code__")?,
            "scoped_ranked_search",
        ),
        (
            ranked
                .getattr("project_index_required")?
                .getattr("__code__")?,
            "empty_result_readiness",
        ),
    ];
    let output = File::options().append(true).open(
        std::env::var_os("AMK_SEARCH_TRACE")
            .ok_or_else(|| PyValueError::new_err("missing trace file"))?,
    )?;
    let spans = Py::new(
        py,
        Spans {
            phases: codes
                .iter()
                .map(|(c, p)| (c.as_ptr() as usize, *p))
                .collect(),
            starts: HashMap::new(),
            output,
        },
    )?;
    let mon = py.import("sys")?.getattr("monitoring")?;
    let tool = (0..6)
        .find(|i| {
            mon.call_method1("get_tool", (*i,))
                .is_ok_and(|v| v.is_none())
        })
        .ok_or_else(|| PyRuntimeError::new_err("no free monitoring tool ID"))?;
    mon.call_method1("use_tool_id", (tool, "amk-eval"))?;
    let events = mon.getattr("events")?;
    let start: u32 = events.getattr("PY_START")?.extract()?;
    let end: u32 = events.getattr("PY_RETURN")?.extract()?;
    let unwind: u32 = events.getattr("PY_UNWIND")?.extract()?;
    for (event, method) in [(start, "start"), (end, "finish"), (unwind, "finish")] {
        mon.call_method1(
            "register_callback",
            (tool, event, spans.getattr(py, method)?),
        )?;
    }
    // PY_UNWIND is global-only. The callback discards unrelated code objects.
    mon.call_method1("set_events", (tool, unwind))?;
    for (code, _) in &codes {
        mon.call_method1("set_local_events", (tool, code, start | end))?;
    }
    py.import("basic_memory.cli.main")?
        .getattr("app")?
        .call0()?;
    Ok(())
}
#[pymodule]
fn amk_eval_bridge(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(trace, m)?)?;
    m.add_function(wrap_pyfunction!(historical, m)?)?;
    Ok(())
}
