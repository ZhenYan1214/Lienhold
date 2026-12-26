//! Reads one gzipped Stellar history-archive bucket on stdin and lists the contracts in it.
//!
//!   curl -s .../bucket-HASH.xdr.gz | mainnet-count OUT.txt WASM_DIR
//!
//! Output lines (ids are hex):
//!   I <contract> <code hash | SAC>   a contract instance
//!   C <code hash>                    a contract's code, also written to WASM_DIR
//!   XI <contract>, XC <code hash>    removed from this list (deleted, or restored from the archive)
//!   END <entries read>               the bucket was read to the end
//!
//! Only the few XDR fields needed are decoded; everything else is skipped by its length.
//! Layouts: Stellar-ledger.x, Stellar-ledger-entries.x and Stellar-contract.x.

use flate2::bufread::MultiGzDecoder;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::Path;

const BUF: usize = 1 << 20;

const META_ENTRY: i32 = -1;
const REMOVED: i32 = 1; // DEADENTRY in the live list, HOT_ARCHIVE_LIVE in the archive

const CONTRACT_DATA: u32 = 6;
const CONTRACT_CODE: u32 = 7;
const ADDRESS_CONTRACT: u32 = 1;
const SCV_CONTRACT_INSTANCE: u32 = 19;
const SCV_LEDGER_KEY_CONTRACT_INSTANCE: u32 = 20;
const EXECUTABLE_WASM: u32 = 0;
const CODE_COST_INPUTS: usize = 4 + 4 + 40; // ContractCodeEntry.ext.v1

struct Xdr<'a>(&'a [u8]);

impl<'a> Xdr<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        head
    }
    fn u32(&mut self) -> u32 {
        u32::from_be_bytes(self.bytes(4).try_into().unwrap())
    }
    fn hash(&mut self) -> String {
        self.bytes(32).iter().map(|b| format!("{b:02x}")).collect()
    }
    /// The contract, if this contract-data key is the contract's own instance.
    fn instance_key(&mut self) -> Option<String> {
        if self.u32() != ADDRESS_CONTRACT {
            return None;
        }
        let id = self.hash();
        (self.u32() == SCV_LEDGER_KEY_CONTRACT_INSTANCE).then_some(id)
    }
}

/// Reads a record's length. `None` at the end of the bucket.
fn next_len(input: &mut impl Read) -> io::Result<Option<usize>> {
    let mut mark = [0u8; 4];
    match input.read_exact(&mut mark) {
        Ok(()) => Ok(Some((u32::from_be_bytes(mark) & 0x7fff_ffff) as usize)),
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

fn removed(mut key: Xdr, out: &mut impl Write) -> io::Result<()> {
    match key.u32() {
        CONTRACT_DATA => match key.instance_key() {
            Some(id) => writeln!(out, "XI {id}"),
            None => Ok(()),
        },
        CONTRACT_CODE => writeln!(out, "XC {}", key.hash()),
        _ => Ok(()),
    }
}

fn entry(mut e: Xdr, out: &mut impl Write, wasm_dir: &Path) -> io::Result<()> {
    e.u32(); // last modified ledger
    match e.u32() {
        CONTRACT_DATA => {
            e.u32(); // ext
            let Some(id) = e.instance_key() else { return Ok(()) };
            e.u32(); // durability
            assert_eq!(e.u32(), SCV_CONTRACT_INSTANCE);
            let code = if e.u32() == EXECUTABLE_WASM { e.hash() } else { "SAC".into() };
            writeln!(out, "I {id} {code}")
        }
        CONTRACT_CODE => {
            if e.u32() == 1 {
                e.bytes(CODE_COST_INPUTS);
            }
            let hash = e.hash();
            let len = e.u32() as usize;
            fs::write(wasm_dir.join(format!("{hash}.wasm")), e.bytes(len))?;
            writeln!(out, "C {hash}")
        }
        _ => Ok(()),
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, out, wasm_dir] = &args[..] else { panic!("usage: mainnet-count OUT.txt WASM_DIR < bucket.xdr.gz") };
    let gz = MultiGzDecoder::new(BufReader::with_capacity(BUF, io::stdin().lock()));
    let mut input = BufReader::with_capacity(BUF, gz);
    let mut out = BufWriter::new(File::create(out)?);
    let (mut record, mut count) = (Vec::new(), 0u64);
    while let Some(len) = next_len(&mut input)? {
        record.resize(len, 0);
        input.read_exact(&mut record)?;
        count += 1;
        let mut x = Xdr(&record);
        match x.u32() as i32 {
            META_ENTRY => {}
            REMOVED => removed(x, &mut out)?,
            _ => entry(x, &mut out, Path::new(wasm_dir))?,
        }
    }
    writeln!(out, "END {count}")?;
    out.flush()
}
