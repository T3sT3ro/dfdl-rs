# The `dfdl` command

`dfdl parse` reads data, `dfdl unparse` writes data, `dfdl generate` writes code for other programs, `dfdl test` runs TDML tests, and `dfdl rules` lists the settings for conformance. Run the examples on this page in the root of the repository. Build the command first:

```sh
cargo build --release -p dfdl-cli
```

## Parse a text file

[examples/points](../examples/points) describes lines of the form `name,x,y`:

```sh
./target/release/dfdl parse -s examples/points/points.dfdl.xsd examples/points/points.csv
```

```xml
<ex:points xmlns:ex="urn:example:points">
  <point>
    <name>origin</name>
    <x>0</x>
    <y>0</y>
  </point>
  <point>
    <name>peak</name>
    <x>12</x>
    <y>-7</y>
  </point>
  <point>
    <name>valley</name>
    <x>-3</x>
    <y>4</y>
  </point>
</ex:points>
```

## Parse binary data from stdin

[examples/readings](../examples/readings) describes a 1-byte version, a 2-byte count and that many 2-byte readings:

```sh
printf '\x01\x00\x03\x00\x15\xff\xf9\x01\x00' | ./target/release/dfdl parse -s examples/readings/readings.dfdl.xsd
```

```xml
<ex:record xmlns:ex="urn:example:readings">
  <version>1</version>
  <count>3</count>
  <reading>21</reading>
  <reading>-7</reading>
  <reading>256</reading>
</ex:record>
```

## Errors

When the data does not match the schema, the command prints where the parser stopped and exits with status 1:

```sh
printf 'origin,0,zero\n' | ./target/release/dfdl parse -s examples/points/points.dfdl.xsd
```

```text
Parse Error: Failed to populate point[1]. Cause: Unable to parse xs:int from text 'zero'
Schema context: element y Location line 30 column 15 in .../examples/points/points.dfdl.xsd
Data location: byte 13 (bit 104)
```

Other options:

- `-r NAME` picks the root element.
- `-I json` writes the infoset as JSON, in the format of Daffodil: arrays are JSON arrays, and names have no namespaces.
- `-o FILE` writes the infoset to a file. `-` stands for stdin or stdout.
- `-D NAME=VALUE` sets an external variable, and `-T NAME=VALUE` sets a Daffodil tunable such as `maxOccursBounds`.
- `--validate` checks facets and occurrence counts. `dfdl unparse` has this option too, and also checks the values that it calculates.
- `--stream` parses again where each parse ends, until the data ends, for data that holds many records. NUL characters separate the infosets. `dfdl unparse --stream` reads such infosets and writes their data one after the other.
- `--resources DIR` adds a directory that absolute schema locations resolve against. Daffodil's `org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd`, which many schemas include, is built in. It defines every property, which helps because DFDL has no default values: if no format defines a property that the data needs, `dfdl` prints a warning or an error.
- `--profile` and `--rule` set how strict `dfdl` is; see [below](#profiles-and-rules).

`dfdl parse --help` lists all options. The exit status is 0 on success, 1 if the schema or the data has errors (validation errors included), and 2 for wrong arguments and files that cannot be read.

## Unparse an infoset

`dfdl unparse` reads an XML infoset, or a JSON one with `-I json`, from a file or stdin and writes the data to stdout, or to the file given with `-o`. Parse a file, change a value and write it back:

```sh
./target/release/dfdl parse -s examples/points/points.dfdl.xsd examples/points/points.csv > points.xml
sed 's|<y>-7</y>|<y>99</y>|' points.xml | ./target/release/dfdl unparse -s examples/points/points.dfdl.xsd
```

```text
origin,0,0
peak,12,99
valley,-3,4
```

In the readings schema, `count` has `dfdl:outputValueCalc="{ fn:count(../reading) }"`, so the unparser computes it, and the infoset can leave it out:

```sh
printf '<ex:record xmlns:ex="urn:example:readings"><version>2</version><reading>5</reading><reading>-1</reading></ex:record>' \
  | ./target/release/dfdl unparse -s examples/readings/readings.dfdl.xsd | od -An -tx1
```

```text
 02 00 02 00 05 ff ff
```

When the infoset does not match the schema, the command says which element is wrong and exits with status 1:

```sh
printf '<ex:points xmlns:ex="urn:example:points"><point><name>a</name><x>abc</x><y>1</y></point></ex:points>' \
  | ./target/release/dfdl unparse -s examples/points/points.dfdl.xsd
```

```text
Unparse Error: Cannot convert 'abc' to xs:int: it is not a valid xs:int
Schema context: element x Location line 29 column 15 in .../examples/points/points.dfdl.xsd
```

## Generate a Wireshark dissector

`dfdl generate wireshark` turns a schema into a dissector, so that [Wireshark](https://www.wireshark.org) shows the elements of a message as fields. The result is one Lua file that needs nothing else:

```sh
./target/release/dfdl generate wireshark -s examples/readings/readings.dfdl.xsd --name readings --udp-port 5000 --tcp-port 5000 -o readings.lua
```

Copy the file to the folder of the personal Lua plugins, which Wireshark lists in *Help → About Wireshark → Folders*, or load it for one run with `wireshark -X lua_script:readings.lua` (or `tshark`). On Ubuntu 26.04, AppArmor does not let `tshark` read files in your home folder: copy the script and the capture to `/tmp`.

- `--name` is the name of the protocol, and starts the names of the fields in display filters: `readings.count > 2`. Choose a name that Wireshark does not use yet.
- `--udp-port` and `--tcp-port` say which packets to dissect. A UDP datagram holds one message. In a TCP stream, messages can follow each other and can continue in the next segment. Both options can be repeated. Without them, select the protocol with *Decode As*.
- `--link-type`, from 147 to 162, is for captures that contain only the protocol, for example from a serial line.
- `-D` sets external variables. Their values are fixed in the dissector.

A dissector shows hidden elements and length prefixes too. Data that does not match the schema gets the expert information "Malformed data".

The generator supports a part of DFDL: binary numbers, text, bytes, bit fields, lengths and counts from expressions, choices, optional elements, arrays, assertions, discriminators, variables, initiators, terminators and most regular expressions. It does not support separators, numbers and dates that are written as text, packed decimals, unordered sequences, layers and encodings from expressions. If a schema uses one of these, the command lists all the places and writes no file.

## Profiles and rules

Schemas in use do not always follow the spec, and Apache Daffodil differs from it in some places. A profile says how `dfdl` treats these cases:

| `--profile` | Problems in the schema | Results |
|---|---|---|
| `default` | Warnings, if they do not change the result | As the spec says |
| `strict` | Errors, for everything that the spec calls an error | As the spec says |
| `daffodil` | Errors only where Daffodil has them | Like Daffodil where it differs from the spec |

`--rule NAME=VALUE` changes one rule of the profile. A *check* finds a problem and has a level: `off`, `warn` or `error`. A *behavior* is a case where the spec and Daffodil give other results, and follows `spec` or `daffodil`. The name of a category (`spec`, `daffodil`, `suspicious`) sets all its checks. Later options win. Messages of checks end with the name of the rule:

```sh
sed 's/ textStandardZeroRep=""//' examples/points/points.dfdl.xsd > points.dfdl.xsd
./target/release/dfdl parse -s points.dfdl.xsd --rule undefined-property=error examples/points/points.csv
```

```text
Schema Definition Error: Property textStandardZeroRep is not defined [undefined-property]
Schema context: element x Location line 29 column 15 in .../points.dfdl.xsd
```

`dfdl rules` lists all rules with their values in each profile. The `daffodil` profile only covers the differences that have a rule. The library has the same settings in `CompileOptions::rules`.

## Encodings

`dfdl:encoding` takes an IANA name or a CCSID, in upper or lower case:

- Unicode: UTF-8, UTF-16 and UTF-32
- ASCII and pages that extend it: ISO-8859-1 to ISO-8859-16, `windows-1250` to `windows-1258`, DOS pages such as `IBM437` and `IBM850`, `KOI8-R`, `KOI8-U`, `macintosh`, `TIS-620`
- EBCDIC: `IBM037`, `IBM273`, `IBM500`, `IBM1047`, `IBM01140` and others
- Japanese, Chinese and Korean: `Shift_JIS`, `Windows-31J`, `EUC-JP`, `GB2312`, `GBK`, `GB18030`, `Big5`, `Big5-HKSCS`, `EUC-KR`, `windows-949`
- DFDL and Daffodil encodings that start with `X-DFDL-`

`Shift_JIS` and `EUC-JP` have only the characters of the Japanese standards. Text from Windows usually needs `Windows-31J`.

The encodings `ISO-2022-JP`, `ISO-2022-KR` and `ISO-2022-CN` are not supported. The meaning of their bytes depends on earlier escape sequences, so a parser cannot search such text for delimiters or start in the middle of it.

## Run TDML test suites

`dfdl test` runs a TDML file, or every `*.tdml` and `*.tdml.xml` file in a directory, and lists the failing test cases with the reason. Names after the file pick test cases, `-n TEXT` picks the test cases whose name contains the text, and `-v` lists the passing test cases too.

```sh
# Two test cases of one suite
./target/release/dfdl test --resources conformance/daffodil/resources conformance/daffodil/resources/org/apache/daffodil/usertests/test-csv.tdml csv_02 csv_03

# The test cases in one directory whose name contains "separator"
./target/release/dfdl test --resources conformance/daffodil/resources -n separator conformance/daffodil/resources/org/apache/daffodil/section14/sequence_groups
```

Error messages are not part of the DFDL spec. A test case that expects an error passes when it gets an error of the expected kind, if the test case names one, that has most of the expected words and all of the expected numbers, even if the text differs. `-v` lists these test cases.
