use super::Records;
use std::{cmp::Reverse, sync::Arc};

pub(crate) type Sort = Option<(usize, bool)>;

// Ordering the decimal point position and significant digits avoids rounding IDs,
// prices or scientific notation through a binary floating point representation.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Number {
    Negative(Reverse<(i128, String)>),
    Zero,
    Positive(i128, String),
}

fn number(s: &str) -> Option<Number> {
    if s.is_empty() {
        return None;
    }
    let unsigned = s.trim_start_matches(['-', '+']);
    let (base, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((base, e)) => (base, e.parse::<i64>().ok()? as i128),
        None => (unsigned, 0),
    };
    let mut digits = base.replace('.', "");
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Some(Number::Zero);
    }
    let position = exponent + base.find('.').unwrap_or(base.len()) as i128
        - (digits.len() - significant.len()) as i128;
    digits.drain(..digits.len() - significant.len());
    digits.truncate(digits.trim_end_matches('0').len());
    Some(if s.starts_with('-') {
        Number::Negative(Reverse((position, digits)))
    } else {
        Number::Positive(position, digits)
    })
}

#[derive(Clone)]
pub(crate) struct Order {
    pub sort: Sort,
    pub indices: Arc<Vec<usize>>,
}

impl Order {
    pub fn new(len: usize) -> Self {
        Self {
            sort: None,
            indices: Arc::new((0..len).collect()),
        }
    }

    pub fn sorted(&self, records: &Records, sort: Sort, numeric: bool) -> Self {
        if self.sort == sort {
            return self.clone();
        }
        let mut order = Self::new(records.len());
        order.sort = sort;
        if let Some((c, descending)) = sort {
            let value = |i: &usize| records.row(*i).get(c).unwrap_or("").trim();
            let rows = Arc::make_mut(&mut order.indices);
            if numeric {
                // Parse each value once. The common integer case needs no allocations.
                let integers: Option<Vec<_>> = rows
                    .iter()
                    .map(|i| {
                        let text = value(i);
                        if text.is_empty() {
                            Some(None)
                        } else {
                            text.parse::<i128>().ok().map(Some)
                        }
                    })
                    .collect();
                if let Some(keys) = integers {
                    rows.sort_by(|&a, &b| {
                        if descending {
                            keys[b].cmp(&keys[a])
                        } else {
                            keys[a].cmp(&keys[b])
                        }
                    });
                } else if descending {
                    rows.sort_by_cached_key(|i| Reverse(number(value(i))));
                } else {
                    rows.sort_by_cached_key(|i| number(value(i)));
                }
            } else {
                // Grouped exports often repeat a source or category on adjacent
                // rows. Only build runs when a sample suggests it will pay off.
                let sample = &rows[..rows.len().min(256)];
                let grouped = sample.len() >= 32
                    && sample
                        .windows(2)
                        .filter(|pair| value(&pair[0]) == value(&pair[1]))
                        .count()
                        >= sample.len() / 2;
                if grouped {
                    let mut runs = Vec::new();
                    let mut start = 0;
                    while start < rows.len() {
                        let key = value(&start);
                        let mut end = start + 1;
                        while end < rows.len() && value(&end) == key {
                            end += 1;
                        }
                        runs.push((key.to_lowercase(), start..end));
                        start = end;
                    }
                    // Equal folded keys keep file order, even across separate runs.
                    runs.sort_unstable_by(|(a, x), (b, y)| {
                        let cmp = if descending { b.cmp(a) } else { a.cmp(b) };
                        cmp.then_with(|| x.start.cmp(&y.start))
                    });
                    rows.clear();
                    for (_, range) in runs {
                        rows.extend(range);
                    }
                } else if descending {
                    rows.sort_by_cached_key(|i| Reverse(value(i).to_lowercase()));
                } else {
                    rows.sort_by_cached_key(|i| value(i).to_lowercase());
                }
            }
        }
        order
    }

    pub fn filtered(&self, records: &Records, filters: &[String]) -> Vec<usize> {
        let filters: Vec<_> = filters
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.is_empty())
            .map(|(c, s)| (c, s.to_lowercase()))
            .collect();
        if filters.is_empty() {
            return self.indices.as_ref().clone();
        }
        self.indices
            .iter()
            .copied()
            .filter(|&i| {
                filters.iter().all(|(c, query)| {
                    let text = records.row(i).get(*c).unwrap_or("");
                    if text.is_ascii() && query.is_ascii() {
                        text.as_bytes()
                            .windows(query.len())
                            .any(|w| w.eq_ignore_ascii_case(query.as_bytes()))
                    } else {
                        text.to_lowercase().contains(query)
                    }
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use csv::StringRecord;
    #[test]
    fn grouped_text_keeps_stable_order_in_both_directions() {
        let values = [" Β ", "A", "β", "b", "a", "", "A"];
        let records: Records = values
            .iter()
            .flat_map(|&v| (0..17).map(move |_| StringRecord::from(vec![v])))
            .collect();
        let mut order = Order::new(records.len());
        for descending in [false, true] {
            let mut expected: Vec<_> = (0..records.len()).collect();
            expected.sort_by_key(|i| values[*i / 17].trim().to_lowercase());
            if descending {
                expected.sort_by_key(|i| Reverse(values[*i / 17].trim().to_lowercase()));
            }
            order = order.sorted(&records, Some((0, descending)), false);
            assert_eq!(*order.indices, expected);
        }
    }

    #[test]
    fn precise_stable_numeric_order() {
        let records: Records = [
            "9007199254740993",
            "9007199254740992",
            "-2",
            "-2.01",
            "0.001",
            "1e-3",
            "0",
        ]
        .iter()
        .map(|s| StringRecord::from(vec![*s]))
        .collect();
        let order = Order::new(records.len()).sorted(&records, Some((0, false)), true);
        assert_eq!(*order.indices, [3, 2, 6, 4, 5, 1, 0]);
        let integers = ["9007199254740993", "9007199254740992"]
            .into_iter()
            .map(|s| StringRecord::from(vec![s]))
            .collect();
        let order = Order::new(2).sorted(&integers, Some((0, false)), true);
        assert_eq!(*order.indices, [1, 0]);
    }

    #[test]
    #[ignore = "manual release benchmark"]
    fn benchmark_sorted_filters() {
        let records: Records = (0..250000u64)
            .map(|i| {
                StringRecord::from(vec![
                    format!("Item {i}"),
                    ((i * 177013) % 250000).to_string(),
                    "some sample text".into(),
                ])
            })
            .collect();
        let start = std::time::Instant::now();
        let order = Order::new(records.len()).sorted(&records, Some((1, false)), true);
        eprintln!("sort {:?}", start.elapsed());
        for filter in ["i", "it", "ite", "item"] {
            let start = std::time::Instant::now();
            assert_eq!(
                order.filtered(&records, &[filter.to_owned()]).len(),
                records.len()
            );
            eprintln!("{filter} {:?}", start.elapsed());
        }
    }
}
