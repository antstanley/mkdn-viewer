use csv::StringRecord;

// Fixed row counts keep random access constant time. Seal each batch so a
// growing table never has to reallocate or copy the entire decoded file.
const BATCH: usize = 4096;

#[derive(Default)]
pub(crate) struct Records {
    batches: Vec<Batch>,
    len: usize,
}

struct Batch {
    text: String,
    // Sentinel at index zero, then the exclusive end of each field and row.
    fields: Vec<u32>,
    rows: Vec<usize>,
}

impl Batch {
    fn compact(&mut self) {
        self.text.shrink_to_fit();
        self.fields.shrink_to_fit();
        self.rows.shrink_to_fit();
    }
}

pub(crate) struct Row<'a> {
    text: &'a str,
    bounds: &'a [u32],
}

impl<'a> Row<'a> {
    pub fn get(&self, col: usize) -> Option<&'a str> {
        let [start, end, ..] = self.bounds.get(col..)? else {
            return None;
        };
        Some(&self.text[*start as usize..*end as usize])
    }
}

impl Records {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn row(&self, index: usize) -> Row<'_> {
        let batch = &self.batches[index / BATCH];
        let local = index % BATCH;
        Row {
            text: &batch.text,
            bounds: &batch.fields[batch.rows[local]..=batch.rows[local + 1]],
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = Row<'_>> {
        (0..self.len).map(|i| self.row(i))
    }

    pub(super) fn compact(&mut self) {
        if let Some(batch) = self.batches.last_mut() {
            batch.compact()
        }
    }

    pub(super) fn push(&mut self, record: &StringRecord) -> std::io::Result<()> {
        if self.len.is_multiple_of(BATCH) {
            self.compact();
            self.batches.push(Batch {
                text: String::new(),
                fields: vec![0],
                rows: vec![0],
            });
        }
        let batch = self.batches.last_mut().unwrap();
        let mut end = batch.text.len();
        if end + record.as_slice().len() > u32::MAX as usize {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "More than 4 GiB of text in a single table batch",
            ));
        }
        batch.text.push_str(record.as_slice());
        batch.fields.reserve(record.len());
        for value in record.iter() {
            end += value.len();
            batch.fields.push(end as u32);
        }
        batch.rows.push(batch.fields.len() - 1);
        self.len += 1;
        Ok(())
    }
}

#[cfg(test)]
impl FromIterator<StringRecord> for Records {
    fn from_iter<T: IntoIterator<Item = StringRecord>>(iter: T) -> Self {
        let mut records = Records::default();
        for row in iter {
            records.push(&row).unwrap()
        }
        records
    }
}

#[test]
fn preserves_empty_ragged_and_unicode_fields_across_batches() {
    let mut rows = Records::default();
    for i in 0..BATCH + 2 {
        let values = if i % 2 == 0 {
            vec!["", "日", ""]
        } else {
            vec!["é"]
        };
        rows.push(&StringRecord::from(values)).unwrap();
    }
    rows.compact();
    assert_eq!(rows.row(BATCH - 1).get(0), Some("é"));
    assert_eq!(rows.row(BATCH).get(0), Some(""));
    assert_eq!(rows.row(BATCH).get(1), Some("日"));
    assert_eq!(rows.row(BATCH).get(2), Some(""));
    assert_eq!(rows.row(BATCH + 1).get(1), None);
}
