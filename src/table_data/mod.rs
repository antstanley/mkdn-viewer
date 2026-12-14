pub(crate) mod query;
pub(crate) mod records;
use csv::StringRecord;
use query::Order;
pub(crate) use records::Records;
use std::{io::Read, path::Path, sync::Arc};

pub(crate) struct Data {
    pub(crate) headers: Vec<String>,
    pub(crate) records: Arc<Records>,
    pub(crate) numeric: Vec<bool>,
    pub(crate) order: Order,
}

impl Data {
    pub fn open(path: &Path, input: impl Read) -> Result<Self, csv::Error> {
        let delimiter =
            if crate::file_input::extension(path).is_some_and(|s| s.eq_ignore_ascii_case("csv")) {
                b','
            } else {
                b'\t'
            };
        Self::read(input, delimiter)
    }

    pub(crate) fn read(input: impl Read, delimiter: u8) -> Result<Self, csv::Error> {
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter)
            .from_reader(input);
        let mut first = StringRecord::new();
        reader.read_record(&mut first)?;
        let mut record = StringRecord::new();
        let mut records = Records::default();
        let mut numeric = vec![true; first.len()];
        while reader.read_record(&mut record)? {
            if record.len() > numeric.len() {
                numeric.resize(record.len(), true);
            }
            for (flag, value) in numeric.iter_mut().zip(record.iter()) {
                if *flag {
                    let value = value.trim();
                    *flag = value.is_empty() || value.parse::<f64>().is_ok_and(f64::is_finite);
                }
            }
            records.push(&record)?;
        }
        records.compact();
        let count = numeric.len();
        let headers = (0..count)
            .map(|i| {
                first
                    .get(i)
                    .filter(|h| !h.trim().is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Column {}", i + 1))
            })
            .collect();
        Ok(Self {
            headers,
            numeric,
            order: Order::new(records.len()),
            records: Arc::new(records),
        })
    }
}
