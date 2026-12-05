//! Búsqueda por teclado en los combos, como en los `<select>` de los navegadores: teclear las
//! primeras letras de un elemento lo selecciona; repetir la misma letra recorre los que empiezan
//! por ella. Funciona con el combo abierto o con el combo cerrado y con el foco.

use eframe::egui;

/// Pausa tras la que se empieza una búsqueda nueva.
const RESET_SECONDS: f64 = 1.0;

/// Si en este frame se ha tecleado texto, devuelve el elemento que debe seleccionarse.
/// `keys[i]` son los textos por los que se reconoce el elemento `i` (ya pasados por [`fold`]).
pub fn pick(ui: &egui::Ui, id: egui::Id, keys: &[Vec<String>], current: Option<usize>) -> Option<usize> {
    let buffer = typed_buffer(ui, id)?;
    find(&buffer, keys, current)
}

/// Texto acumulado de la búsqueda, o `None` si en este frame no se ha tecleado nada.
fn typed_buffer(ui: &egui::Ui, id: egui::Id) -> Option<String> {
    let typed: String = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    });
    if typed.is_empty() {
        return None;
    }
    let id = id.with("type_ahead");
    let now = ui.input(|i| i.time);
    let (mut buffer, last) = ui.data(|d| d.get_temp::<(String, f64)>(id)).unwrap_or_default();
    if now - last > RESET_SECONDS {
        buffer.clear();
    }
    buffer.push_str(&fold(&typed));
    ui.data_mut(|d| d.insert_temp(id, (buffer.clone(), now)));
    Some(buffer)
}

fn find(buffer: &str, keys: &[Vec<String>], current: Option<usize>) -> Option<usize> {
    let starts = |i: usize, prefix: &str| keys[i].iter().any(|key| key.starts_with(prefix));
    let mut chars = buffer.chars();
    let first = chars.next()?;
    // "a", "aa", "aaa"…: recorrer los elementos que empiezan por esa letra, a partir del actual.
    if chars.all(|c| c == first) {
        let prefix = first.to_string();
        let start = current.map_or(0, |i| i + 1);
        let found = (0..keys.len()).map(|n| (start + n) % keys.len()).find(|&i| starts(i, &prefix));
        if buffer.chars().count() == 1 || found.is_some() {
            return found;
        }
    }
    (0..keys.len()).find(|&i| starts(i, buffer))
}

/// Minúsculas y sin tildes, para comparar como lo teclea el usuario.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(items: &[&str]) -> Vec<Vec<String>> {
        items.iter().map(|s| vec![fold(s)]).collect()
    }

    #[test]
    fn finds_by_prefix_and_cycles() {
        let k = keys(&["Español", "Inglés", "Euskera", "Catalán"]);
        assert_eq!(find("es", &k, None), Some(0));
        assert_eq!(find("eu", &k, Some(0)), Some(2));
        assert_eq!(find("e", &k, Some(0)), Some(2));
        assert_eq!(find("ee", &k, Some(2)), Some(0));
        assert_eq!(find("cata", &k, None), Some(3));
        assert_eq!(find("x", &k, None), None);
        assert_eq!(fold("Inglés"), "ingles");
    }
}
