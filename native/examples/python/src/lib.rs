use pyo3::prelude::*;

#[pyfunction]
fn greeting(name: &str) -> String {
    format!("hello, {name}")
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(greeting, m)?)
}
