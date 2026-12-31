//! The `dfdl` command: parse and unparse data with a DFDL schema, generate code from it, or run
//! TDML test suites.

use clap::builder::{PossibleValuesParser, TypedValueParser};
use clap::{Args, Parser, Subcommand};
use dfdl::{
    Behavior, Category, Check, DiagKind, Diagnostic, ExternalVariable, FileBlobs, Options, ParseOptions, Processor,
    Profile, Rules, UnparseOptions, ValidationMode,
};
use dfdl_codegen::wireshark;
use dfdl_tdml::Runner;
use dfdl_tdml::run::{Listing, find_files, write_results};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser)]
#[command(
    name = "dfdl",
    version,
    about = "Parse and unparse data with a DFDL schema, generate code from it, or run TDML test suites."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Parse data with a DFDL schema and write the infoset as XML or JSON.
    Parse(ParseArgs),
    /// Write data from an XML or JSON infoset with a DFDL schema.
    Unparse(UnparseArgs),
    /// Generate code from a DFDL schema.
    #[command(subcommand)]
    Generate(Generate),
    /// Run TDML test suites.
    Test(TestArgs),
    /// List the rules, which say how strict dfdl is and where it follows Apache Daffodil.
    Rules,
}

#[derive(Subcommand)]
enum Generate {
    /// Generate a Wireshark dissector in Lua. Without a port or a link type, choose the
    /// protocol in Wireshark with "Decode As".
    Wireshark(WiresharkArgs),
}

/// The rules that a schema is compiled and used with.
#[derive(Args)]
struct RuleArgs {
    /// The values of all rules; see 'dfdl rules'
    #[arg(long = "profile", value_name = "PROFILE", default_value = "default", value_parser = profile_parser())]
    profile: Profile,

    /// The value of a rule or category, such as undefined-property=error; see 'dfdl rules'
    #[arg(long = "rule", value_name = "NAME=VALUE", value_parser = name_value)]
    rules: Vec<(String, String)>,
}

impl RuleArgs {
    /// The rules of the profile, with the changes of the --rule options in their order.
    fn rules(&self) -> Result<Rules, String> {
        let mut r = Rules::profile(self.profile);
        self.rules.iter().try_for_each(|(name, value)| r.set(name, value))?;
        Ok(r)
    }
}

/// Reads a profile, and lists the profiles in the help text.
fn profile_parser() -> impl TypedValueParser<Value = Profile> {
    PossibleValuesParser::new(Profile::ALL.iter().map(|p| p.name())).try_map(|s| s.parse::<Profile>())
}

/// The format of an infoset.
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum InfosetType {
    Xml,
    Json,
}

#[derive(Args)]
struct SchemaArgs {
    /// The DFDL schema
    #[arg(short = 's', long = "schema", value_name = "FILE")]
    schema: PathBuf,

    /// A directory that schema locations resolve against
    #[arg(long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,

    /// The value of an external variable; NAME can be {NAMESPACE}NAME
    #[arg(short = 'D', long = "variable", value_name = "NAME=VALUE", value_parser = name_value)]
    variables: Vec<(String, String)>,

    /// The value of a Daffodil tunable, such as maxOccursBounds=1000
    #[arg(short = 'T', long = "tunable", value_name = "NAME=VALUE", value_parser = name_value)]
    tunables: Vec<(String, String)>,

    #[command(flatten)]
    rules: RuleArgs,
}

#[derive(Args)]
struct ParseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element; NAME can be {NAMESPACE}NAME (default: the first global element)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the infoset to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// The format of the infoset; JSON has the format of Daffodil, without namespaces
    #[arg(short = 'I', long = "infoset-type", value_name = "TYPE", default_value = "xml")]
    infoset_type: InfosetType,

    /// Check facets and occurrence bounds after parsing
    #[arg(long)]
    validate: bool,

    /// Parse again where each parse ends, until the data ends; NUL characters separate the infosets
    #[arg(long)]
    stream: bool,

    /// Where to write the data of blobs (dfdlx:objectKind='bytes')
    /// [default: dfdl-blobs in the temporary directory]
    #[arg(long = "blob-dir", value_name = "DIR")]
    blob_dir: Option<PathBuf>,

    /// Data file to parse (default: stdin)
    data_file: Option<PathBuf>,
}

#[derive(Args)]
struct UnparseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element; NAME can be {NAMESPACE}NAME (default: the root element of the infoset)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the data to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// The format of the infoset; JSON has the format of Daffodil, without namespaces
    #[arg(short = 'I', long = "infoset-type", value_name = "TYPE", default_value = "xml")]
    infoset_type: InfosetType,

    /// Check facets and occurrence bounds after unparsing
    #[arg(long)]
    validate: bool,

    /// Unparse each of the infosets that NUL characters separate, one after the other
    #[arg(long)]
    stream: bool,

    /// Infoset to unparse (default: stdin)
    infoset_file: Option<PathBuf>,
}

#[derive(Args)]
struct WiresharkArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element; NAME can be {NAMESPACE}NAME (default: the first global element)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the dissector to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// The name of the protocol, also in display filters (default: the name of the root element)
    #[arg(long = "name", value_name = "NAME")]
    name: Option<String>,

    /// A UDP port of the protocol; each datagram is one message
    #[arg(long = "udp-port", value_name = "PORT")]
    udp_ports: Vec<u16>,

    /// A TCP port of the protocol; the messages follow each other in the stream
    #[arg(long = "tcp-port", value_name = "PORT")]
    tcp_ports: Vec<u16>,

    /// The link type of captures that contain only the protocol: 147 to 162, which are for
    /// private use
    #[arg(long = "link-type", value_name = "NUMBER", value_parser = clap::value_parser!(u8).range(147..=162))]
    link_type: Option<u8>,
}

#[derive(Args)]
struct TestArgs {
    /// A directory that schema locations resolve against
    #[arg(long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,

    /// Run only test cases whose name contains this text
    #[arg(short = 'n', long = "name", value_name = "NAME")]
    name: Option<String>,

    /// List the passing test cases too
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,

    #[command(flatten)]
    rules: RuleArgs,

    /// A TDML file, or a directory to search for *.tdml and *.tdml.xml files
    path: PathBuf,

    /// Run only the test cases with these names
    names: Vec<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let res = match cli.command {
        Command::Parse(args) => parse(args),
        Command::Unparse(args) => unparse(args),
        Command::Generate(Generate::Wireshark(args)) => generate_wireshark(args),
        Command::Test(args) => test(args),
        Command::Rules => list_rules(),
    };
    match res {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::from(2)
        }
    }
}

/// Reads `NAME=VALUE`.
fn name_value(s: &str) -> Result<(String, String), String> {
    let (name, value) = s.split_once('=').ok_or("expected NAME=VALUE")?;
    Ok((name.to_string(), value.to_string()))
}

/// Reads `{NAMESPACE}NAME` or `NAME`. Without a namespace, the name matches any namespace.
fn qualified(name: &str) -> (Option<String>, String) {
    match name.strip_prefix('{').and_then(|r| r.split_once('}')) {
        Some((ns, local)) => (Some(ns.to_string()), local.to_string()),
        None => (None, name.to_string()),
    }
}

fn variables(args: &SchemaArgs) -> Vec<ExternalVariable> {
    let var = |(name, value): &(String, String)| {
        let (ns, local) = qualified(name);
        ExternalVariable { ns, local, value: value.clone() }
    };
    args.variables.iter().map(var).collect()
}

/// Compiles the schema. Prints the diagnostics and returns `None` if it has errors.
fn compile(args: &SchemaArgs, root: Option<(Option<String>, String)>) -> Result<Option<Processor>, String> {
    let mut opts = Options { resource_roots: args.resources.clone(), ..Default::default() };
    opts.compile.root = root;
    opts.compile.rules = args.rules.rules()?;
    for (name, value) in &args.tunables {
        opts.compile.set_tunable(name, value)?;
    }
    std::fs::metadata(&args.schema).map_err(|e| format!("{}: {e}", args.schema.display()))?;
    match Processor::compile_file(&args.schema, &opts) {
        Ok(p) => {
            for w in p.warnings() {
                eprintln!("{w}");
            }
            Ok(Some(p))
        }
        Err(diags) => {
            for d in &diags.0 {
                eprintln!("{d}");
            }
            Ok(None)
        }
    }
}

/// Prints the diagnostics of one parse or unparse. Warnings about the schema are the same for
/// all parts of a stream, so this skips the ones in `printed`.
fn print_diagnostics(diagnostics: &[Diagnostic], printed: &mut BTreeSet<String>) {
    for d in diagnostics {
        if d.rule.is_none() || printed.insert(d.message.clone()) {
            eprintln!("{d}");
        }
    }
}

/// Reads a file, or stdin without one or for `-`.
fn read_input(file: Option<&Path>) -> Result<Vec<u8>, String> {
    match file.filter(|f| *f != Path::new("-")) {
        Some(f) => std::fs::read(f).map_err(|e| format!("{}: {e}", f.display())),
        None => {
            let mut v = Vec::new();
            std::io::stdin().read_to_end(&mut v).map_err(|e| format!("stdin: {e}"))?;
            Ok(v)
        }
    }
}

/// Where a command writes its output: a file, or stdout without one or for `-`. The file is
/// created when the first bytes are written, so that a command that fails at once leaves no
/// file behind.
struct Output<'a> {
    file: Option<&'a Path>,
    writer: Option<Box<dyn Write>>,
}

impl<'a> Output<'a> {
    fn new(file: Option<&'a Path>) -> Self {
        Output { file: file.filter(|f| *f != Path::new("-")), writer: None }
    }

    /// Writes and flushes `data`, so that the parts of a stream appear when they are ready.
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        let name = self.file.map_or("stdout".to_string(), |f| f.display().to_string());
        let writer = match &mut self.writer {
            Some(w) => w,
            None => self.writer.insert(match self.file {
                Some(f) => {
                    Box::new(std::io::BufWriter::new(std::fs::File::create(f).map_err(|e| format!("{name}: {e}"))?))
                }
                None => Box::new(std::io::stdout().lock()),
            }),
        };
        writer.write_all(data).and_then(|()| writer.flush()).map_err(|e| format!("{name}: {e}"))
    }
}

fn parse(args: ParseArgs) -> Result<ExitCode, String> {
    let Some(p) = compile(&args.schema, args.root.as_deref().map(qualified))? else { return Ok(ExitCode::FAILURE) };
    let data = read_input(args.data_file.as_deref())?;
    let validation = if args.validate { ValidationMode::Limited } else { ValidationMode::Off };
    let dir = args.blob_dir.unwrap_or_else(|| std::env::temp_dir().join("dfdl-blobs"));
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(dir))));
    let mut opts = ParseOptions { validation, variables: variables(&args.schema), blobs, start_bit: 0 };
    let total = data.len() as u64 * 8;
    let mut output = Output::new(args.output.as_deref());
    let mut printed = BTreeSet::new();
    loop {
        let out = p.parse(&data, &opts);
        print_diagnostics(&out.diagnostics, &mut printed);
        if let Some(e) = &out.error {
            eprintln!("{e}");
            return Ok(ExitCode::FAILURE);
        }
        let infoset = match args.infoset_type {
            InfosetType::Xml => p.to_xml(&out.infoset),
            InfosetType::Json => Ok(p.to_json(&out.infoset)),
        };
        let infoset = match infoset {
            Ok(i) => i,
            Err(m) => {
                eprintln!("{m}");
                return Ok(ExitCode::FAILURE);
            }
        };
        output.write(format!("{infoset}\n").as_bytes())?;
        if out.diagnostics.iter().any(|d| d.kind == DiagKind::ValidationError) {
            return Ok(ExitCode::FAILURE);
        }
        let end = out.bits_consumed;
        if end >= total {
            return Ok(ExitCode::SUCCESS);
        }
        if !args.stream {
            eprintln!("{}", left_over(&data, end));
            return Ok(ExitCode::FAILURE);
        }
        if end == opts.start_bit {
            eprintln!("The parse at bit {end} used no data, so the stream stops. {}", left_over(&data, end));
            return Ok(ExitCode::FAILURE);
        }
        output.write(b"\0")?;
        opts.start_bit = end;
    }
}

fn unparse(args: UnparseArgs) -> Result<ExitCode, String> {
    let source = args.infoset_file.as_ref().map_or("stdin".to_string(), |f| f.display().to_string());
    let bytes = read_input(args.infoset_file.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("{source}: the infoset is not UTF-8: {e}"))?;
    let json = args.infoset_type == InfosetType::Json;
    let texts: Vec<&str> = match args.stream {
        true => text.split('\0').filter(|t| !t.trim().is_empty()).collect(),
        false => vec![&text],
    };
    let read = |n: usize| {
        let input = if json { dfdl::from_json(texts[n]) } else { dfdl::from_xml(texts[n]) };
        let which = if args.stream { format!("{source}: infoset {}", n + 1) } else { source.clone() };
        input.map_err(|e| format!("{which}: {e}"))
    };
    if texts.is_empty() {
        return Err(format!("{source}: there is no infoset"));
    }
    let first = read(0)?;
    let root = match &args.root {
        Some(r) => qualified(r),
        // A JSON infoset has no namespaces.
        None => ((!json).then(|| first.name.ns.clone()), first.name.local.clone()),
    };
    let Some(p) = compile(&args.schema, Some(root))? else { return Ok(ExitCode::FAILURE) };
    // Relative blob URIs are relative to the current directory.
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(std::env::temp_dir()))));
    let validation = if args.validate { ValidationMode::Limited } else { ValidationMode::Off };
    let opts = UnparseOptions { validation, variables: variables(&args.schema), match_local_names: json, blobs };
    let mut output = Output::new(args.output.as_deref());
    let mut printed = BTreeSet::new();
    let mut first = Some(first);
    for n in 0..texts.len() {
        let input = match first.take() {
            Some(f) => f,
            None => read(n)?,
        };
        let out = p.unparse(&input, &opts);
        print_diagnostics(&out.diagnostics, &mut printed);
        if let Some(e) = &out.error {
            eprintln!("{e}");
            return Ok(ExitCode::FAILURE);
        }
        output.write(&out.data)?;
        if !out.bit_len.is_multiple_of(8) {
            let which = if args.stream { format!("The data of infoset {}", n + 1) } else { "The data".to_string() };
            eprintln!(
                "{which} is {} bits long, so the last {} bits of its last byte are not used",
                out.bit_len,
                8 - out.bit_len % 8
            );
        }
        if out.diagnostics.iter().any(|d| d.kind == DiagKind::ValidationError) {
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn generate_wireshark(args: WiresharkArgs) -> Result<ExitCode, String> {
    let Some(p) = compile(&args.schema, args.root.as_deref().map(qualified))? else { return Ok(ExitCode::FAILURE) };
    let variable = |v: ExternalVariable| wireshark::ExternalVariable { ns: v.ns, local: v.local, value: v.value };
    let options = wireshark::Options {
        name: args.name,
        udp_ports: args.udp_ports,
        tcp_ports: args.tcp_ports,
        user_link: args.link_type.map(|n| n - 147),
        variables: variables(&args.schema).into_iter().map(variable).collect(),
    };
    match wireshark::generate(p.schema(), p.root(), &options) {
        Ok(lua) => {
            Output::new(args.output.as_deref()).write(lua.as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Err(problems) => {
            problems.0.iter().for_each(|d| eprintln!("{d}"));
            Ok(ExitCode::FAILURE)
        }
    }
}

/// Describes the data after the parsed part, in bytes if the parser stopped at a byte.
fn left_over(data: &[u8], consumed: u64) -> String {
    let total = data.len() as u64 * 8;
    if !consumed.is_multiple_of(8) {
        return format!("Left over data: the schema describes {consumed} of {total} bits");
    }
    let rest = &data[(consumed / 8) as usize..];
    let head = &rest[..rest.len().min(16)];
    let more = if head.len() < rest.len() { " ..." } else { "" };
    let shown = match std::str::from_utf8(head) {
        Ok(s) if !s.chars().any(char::is_control) => format!("\"{s}\"{more}"),
        _ => format!("{}{more}", head.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")),
    };
    format!("Left over data: {} byte(s) after byte {} were not parsed: {shown}", rest.len(), consumed / 8)
}

/// Lists the rules with their values in each profile.
fn list_rules() -> Result<ExitCode, String> {
    let mut out = String::from(
        "A check finds a problem in a schema. Its value is off, warn or error.\n\
         Use --rule NAME=VALUE to change one check, or all checks of a category.\n",
    );
    let row = |name: &str, values: [&str; 3], about: &str| {
        let [d, s, daf] = values;
        format!("  {name:<30}{d:<10}{s:<10}{daf:<10}{about}\n")
    };
    let header = |title: &str| format!("\n{title}\n{}", row("", ["default", "strict", "daffodil"], ""));
    for (category, about) in Category::ALL.iter().map(|c| (*c, c.about())) {
        out += &header(&format!("{category}: {about}"));
        for c in Check::ALL.iter().filter(|c| c.category() == category) {
            let levels = [Profile::Default, Profile::Strict, Profile::Daffodil].map(|p| c.level_in(p).name());
            out += &row(c.name(), levels, c.about());
        }
    }
    out += "\nA behavior is a case where the spec and Daffodil give other results for the same schema.\n\
            Its value is spec or daffodil.\n";
    out += &header("behaviors");
    for b in Behavior::ALL {
        out += &row(b.name(), ["spec", "spec", "daffodil"], &format!("spec: {}", b.spec()));
        out += &row("", ["", "", ""], &format!("daffodil: {}", b.daffodil()));
    }
    let lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    Output::new(None).write(format!("{}\n", lines.join("\n")).as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn test(args: TestArgs) -> Result<ExitCode, String> {
    let files = find_files(&args.path)?;
    std::panic::set_hook(Box::new(|_| {}));
    let runner = Runner::new(args.resources).with_rules(args.rules.rules()?);
    let (name, names) = (args.name.clone(), args.names.clone());
    let filter = move |n: &str| {
        name.as_ref().is_none_or(|f| n.contains(f.as_str())) && (names.is_empty() || names.iter().any(|m| m == n))
    };
    let done = runner.run_files(&files, &filter);
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    let listing = Listing { failing: true, passing: args.verbose, wording: false };
    let totals = write_results(&mut o, &done, listing).map_err(|e| format!("stdout: {e}"))?;
    // Test cases that the command line asks for, but that no suite has.
    let ran: BTreeSet<&str> = done.iter().flat_map(|d| d.results.iter().flatten()).map(|r| r.name.as_str()).collect();
    let mut missing: Vec<String> =
        args.names.iter().filter(|n| !ran.contains(n.as_str())).map(|n| format!("No test case named '{n}'")).collect();
    if let Some(f) = args.name.as_ref().filter(|_| ran.is_empty() && args.names.is_empty()) {
        missing.push(format!("No test case name contains '{f}'"));
    }
    for m in &missing {
        let _ = writeln!(o, "{m}");
    }
    if totals.wording > 0 {
        let _ = writeln!(
            o,
            "{} of the passed test cases got an error of the expected kind, but with other text than \
             they expect (-v lists them)",
            totals.wording
        );
    }
    let ok = missing.is_empty() && totals.failed == 0 && totals.unloaded == 0;
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
