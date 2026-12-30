# Formats

DFDL schemas for binary formats, written for this repository. [#82](https://github.com/T3sT3ro/dfdl-rs/issues/82) tracks which formats are done, and lists public schemas for others.

Each format has its own directory, `<category>/<name>`, with the category and the name from the [Kaitai format gallery](https://formats.kaitai.io):

| File | Content |
|---|---|
| `<name>.dfdl.xsd` | The schema. The root element has the name of the format, and the target namespace is `urn:dfdl-rs:formats:<name>` |
| `<name>.tdml` | Tests: at least one sample that is read and written again, and one that must fail |
| other files | Samples and their infosets, if they are too long for the TDML file |

Rules for a format:

- It works with the profiles `strict`, `default` and `daffodil`, and uses no layers or functions that Daffodil does not have.
- Elements have the names of the Kaitai format, so that the results can be compared.
- The unparser computes counts, lengths and signatures, so an infoset can leave them out.
- An array that goes to the end of its data has a discriminator with the pattern `[\x00-\xFF]`. Without it, an error in an element ends the array, and the rest of the data is lost without a message.
- Types that several formats need, such as dates and integers of variable length, are in `common`. A schema imports them with a relative path, such as `../../common/dos_datetime/dos_datetime.dfdl.xsd`.
- Samples are made for this repository, and a comment says how. Do not copy samples that have no license.
- If the schema follows a `.ksy` file, check its license first. Do not follow files with a copyleft license.

`cargo test -p dfdl-tdml --test formats` runs the tests of all formats, as CI does. To run one:

```sh
./target/release/dfdl test formats/filesystem/mbr_partition_table
```
