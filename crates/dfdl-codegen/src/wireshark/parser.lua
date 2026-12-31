-- The parser: reads data as the DFDL schema says, and builds a tree of nodes. It does not
-- use the Wireshark API, and works with Lua 5.1 to 5.4.

local floor, ceil, fmod, huge = math.floor, math.ceil, math.fmod, math.huge
local byte, char, sub, format = string.byte, string.char, string.sub, string.format

-- Every integer below this limit is exact as a Lua number. Larger integers are strings of
-- decimal digits.
local EXACT = 9007199254740992

-- The state of the current parse:
--   data, total, limit   the data, its length in bits, and where the current element must end
--   pos, lsb             the position in bits, and whether the bit order is least significant first
--   parent, root         the element that gets the next node, and the root element
--   points, owned        the points of uncertainty, and how many of them the next term starts
--   index                the occurrence indexes of the enclosing arrays
--   vars                 the current instance of each DFDL variable
--   delimiters           the terminators in scope, as lists of byte strings
--   warnings, nodes      failed assertions that are not errors, and the number of nodes
local S

-- A parse error: the parser goes on with the next possibility, if there is one. `short` is
-- true if more data could change the result.
local function fail(message, short)
  error({ parse = true, message = message, pos = S.pos, short = short }, 0)
end

-- An error that ends the parse. A discriminator that ends in this error is false, unless
-- `always` is true.
local function stop(message, always)
  error({ message = message, pos = S.pos, always = always }, 0)
end

local function need(bits)
  if S.pos + bits > S.limit then
    fail(format("%.0f bits are needed, but only %.0f are left", bits, S.limit - S.pos), S.limit == S.total)
  end
end

local function skip(bits)
  need(bits)
  S.pos = S.pos + bits
end

local function align(bits)
  local rest = S.pos % bits
  if rest ~= 0 then skip(bits - rest) end
end

-- Numbers in the data --------------------------------------------------------------------

-- The `width` <= 8 bits at `pos` as a number.
local function bits_at(pos, width)
  local i, offset = floor(pos / 8) + 1, pos % 8
  local a, w = byte(S.data, i), offset + width
  if w <= 8 then
    if S.lsb then return floor(a / 2 ^ offset) % 2 ^ width end
    return floor(a / 2 ^ (8 - w)) % 2 ^ width
  end
  local b = byte(S.data, i + 1)
  if S.lsb then return floor((a + b * 256) / 2 ^ offset) % 2 ^ width end
  return floor((a * 256 + b) / 2 ^ (16 - w)) % 2 ^ width
end

-- The base-256 digits of the `bits` bits at `pos`, the most significant digit first. The
-- first digit can have less than 8 bits.
local function digits_at(pos, bits, little)
  local n, top, digits = ceil(bits / 8), (bits - 1) % 8 + 1, {}
  if little or S.lsb then
    for i = 1, n do digits[i] = bits_at(pos + 8 * (n - i), i == 1 and top or 8) end
  else
    digits[1] = bits_at(pos, top)
    for i = 2, n do digits[i] = bits_at(pos + top + 8 * (i - 2), 8) end
  end
  return digits, top
end

-- The decimal digits of the number with the given base-256 digits.
local function decimal(digits)
  local limbs = { 0 } -- base 10^7, the least significant limb first
  for _, d in ipairs(digits) do
    for i = 1, #limbs do
      local v = limbs[i] * 256 + d
      limbs[i] = v % 10000000
      d = floor(v / 10000000)
    end
    if d > 0 then limbs[#limbs + 1] = d end
  end
  local out = { format("%.0f", limbs[#limbs]) }
  for i = #limbs - 1, 1, -1 do out[#out + 1] = format("%07.0f", limbs[i]) end
  return table.concat(out)
end

-- The integer in the `bits` bits at `pos`. The bits must be available.
local function integer_at(pos, bits, little, signed)
  if bits == 0 then return 0 end
  local digits, top = digits_at(pos, bits, little)
  local negative = signed and bits > 1 and digits[1] >= 2 ^ (top - 1)
  if negative then
    -- The magnitude is the two's complement.
    local carry = 1
    for i = #digits, 1, -1 do
      local base = i == 1 and 2 ^ top or 256
      local d = base - 1 - digits[i] + carry
      digits[i], carry = d % base, d >= base and 1 or 0
    end
    if carry == 1 then digits[1] = 2 ^ top end
  end
  local v = 0.0
  for _, d in ipairs(digits) do v = v * 256 + d end
  if v < EXACT then return negative and -v or v end
  return (negative and "-" or "") .. decimal(digits)
end

local function float_at(pos, bits, little)
  local d = digits_at(pos, bits, little)
  local sign = d[1] >= 128 and -1 or 1
  local exponent, mantissa, bias, places
  if bits == 32 then
    exponent = d[1] % 128 * 2 + floor(d[2] / 128)
    mantissa, bias, places = d[2] % 128, 127, 23
  else
    exponent = d[1] % 128 * 16 + floor(d[2] / 16)
    mantissa, bias, places = d[2] % 16, 1023, 52
  end
  for i = 3, #d do mantissa = mantissa * 256 + d[i] end
  if exponent == 2 * bias + 1 then
    if mantissa ~= 0 then return huge - huge end
    return sign * huge
  end
  if exponent == 0 then return sign * mantissa * 2.0 ^ (1 - bias - places) end
  return sign * (1 + mantissa / 2.0 ^ places) * 2.0 ^ (exponent - bias)
end

-- `bits` bits as a string of bytes. The unused bits of the last byte are zero.
local function bytes_at(pos, bits)
  if pos % 8 == 0 and bits % 8 == 0 then return sub(S.data, pos / 8 + 1, (pos + bits) / 8) end
  local out = {}
  for p = pos, pos + bits - 1, 8 do
    local w = math.min(8, pos + bits - p)
    local v = bits_at(p, w)
    if w < 8 and not S.lsb then v = v * 2 ^ (8 - w) end
    out[#out + 1] = char(v)
  end
  return table.concat(out)
end

-- Text -----------------------------------------------------------------------------------

local REPLACEMENT = "\239\191\189" -- U+FFFD

local function utf8_char(c)
  if c < 0x80 then return char(c) end
  if c < 0x800 then return char(0xC0 + floor(c / 0x40), 0x80 + c % 0x40) end
  if c < 0x10000 then
    return char(0xE0 + floor(c / 0x1000), 0x80 + floor(c / 0x40) % 0x40, 0x80 + c % 0x40)
  end
  return char(0xF0 + floor(c / 0x40000), 0x80 + floor(c / 0x1000) % 0x40, 0x80 + floor(c / 0x40) % 0x40, 0x80 + c % 0x40)
end

local function is_surrogate(c) return c >= 0xD800 and c < 0xE000 end

-- A decoder gets a position and the end of the text, and returns a character and its length
-- in bits. For data that is not text, the character is nil. If the text ends inside of the
-- character, the length is nil too.

-- The decoder of an encoding whose characters all have `width` bits. `chars` gives the
-- character of each code unit.
local function table_decoder(width, chars, lsb)
  return function(pos, limit)
    if pos + width > limit then return nil end
    local saved = S.lsb
    if lsb ~= nil then S.lsb = lsb end
    local unit = bits_at(pos, width)
    S.lsb = saved
    return chars[unit + 1], width
  end
end

local function byte_at(pos, limit)
  return pos + 8 <= limit and bits_at(pos, 8) or nil
end

local function ascii(pos, limit)
  local b = byte_at(pos, limit)
  if not b then return nil end
  return b < 0x80 and char(b) or nil, 8
end

local function latin1(pos, limit)
  local b = byte_at(pos, limit)
  if not b then return nil end
  return utf8_char(b), 8
end

local function utf8(pos, limit)
  local b = byte_at(pos, limit)
  if not b then return nil end
  if b < 0x80 then return char(b), 8 end
  if b < 0xC0 or b > 0xF4 then return nil, 8 end
  local n = b < 0xE0 and 2 or b < 0xF0 and 3 or 4
  local c = b % 2 ^ (7 - n)
  for k = 1, n - 1 do
    local d = byte_at(pos + 8 * k, limit)
    if not d then return nil end
    if d < 0x80 or d >= 0xC0 then return nil, 8 * k end
    c = c * 64 + d % 64
  end
  local least = n == 2 and 0x80 or n == 3 and 0x800 or 0x10000
  if c < least or c > 0x10FFFF or is_surrogate(c) then return nil, 8 * n end
  return utf8_char(c), 8 * n
end

local function utf16(little)
  local function unit(pos, limit)
    local a, b = byte_at(pos, limit), byte_at(pos + 8, limit)
    if not b then return nil end
    return little and b * 256 + a or a * 256 + b
  end
  return function(pos, limit)
    local u = unit(pos, limit)
    if not u then return nil end
    if not is_surrogate(u) then return utf8_char(u), 16 end
    local low = u < 0xDC00 and unit(pos + 16, limit)
    if low and low >= 0xDC00 and low < 0xE000 then
      return utf8_char(0x10000 + (u - 0xD800) * 0x400 + low - 0xDC00), 32
    end
    return nil, 16
  end
end

local function utf32(little)
  return function(pos, limit)
    if pos + 32 > limit then return nil end
    local c = 0
    for k = 0, 3 do c = c * 256 + byte_at(pos + 8 * (little and 3 - k or k), limit) end
    if c > 0x10FFFF or is_surrogate(c) then return nil, 32 end
    return utf8_char(c), 32
  end
end

-- The text from the current position to `stop_at`. If the text ends inside of a character,
-- that character is skipped if the length is in bytes.
local function decode(e, stop_at)
  local out, pos = {}, S.pos
  while pos < stop_at do
    local c, n = e.decode(pos, stop_at)
    if not n then
      if e.unit == 8 then break end
      if e.strict then fail("The text ends inside of a character") end
      out[#out + 1] = REPLACEMENT
      break
    end
    if not c and e.strict then fail("The data is not text in the encoding " .. e.encoding) end
    out[#out + 1] = c or REPLACEMENT
    pos = pos + n
  end
  return out
end

-- The next `count` characters and where they end.
local function decode_characters(e, count)
  local out, pos = {}, S.pos
  for i = 1, count do
    local c, n = e.decode(pos, S.limit)
    if not n then
      fail(format("%.0f characters are needed, but only %.0f are left", count, i - 1), S.limit == S.total)
    end
    if not c and e.strict then fail("The data is not text in the encoding " .. e.encoding) end
    out[i] = c or REPLACEMENT
    pos = pos + n
  end
  return out, pos
end

-- Splits a string into its characters.
local function characters(s)
  local out = {}
  for c in s:gmatch("[^\128-\191][\128-\191]*") do out[#out + 1] = c end
  return out
end

-- Values ---------------------------------------------------------------------------------

-- A value has a type `k` and the Lua value `v`: "int" (a number or a string of digits),
-- "dec" and "dbl" and "flt" (numbers), "str", "bool", and "hex" (a string of bytes). The
-- digits of a decimal that is not exact as a number are in `s`.
local TRUE, FALSE = { k = "bool", v = true }, { k = "bool", v = false }

local function int(v) return { k = "int", v = v } end
local function dec(v) return { k = "dec", v = v } end
local function dbl(v) return { k = "dbl", v = v } end
local function str(v) return { k = "str", v = v } end
local function hex(v) return { k = "hex", v = v } end
local function bool(v) return v and TRUE or FALSE end

local NUMERIC = { int = true, dec = true, dbl = true, flt = true }

local function to_hex(bytes)
  return (bytes:gsub(".", function(c) return format("%02X", byte(c)) end))
end

local function digits_of(v) return type(v) == "string" and v or format("%.0f", v) end

-- True if the number is a multiple of 2^-20 that is small enough to add and subtract exactly.
local function is_dyadic(v)
  return v > -2147483648 and v < 2147483648 and floor(v * 1048576) == v * 1048576
end

local function to_string(value)
  local k, v = value.k, value.v
  if k == "str" then return v end
  if k == "bool" then return v and "true" or "false" end
  if k == "hex" then return to_hex(v) end
  if k == "int" then return digits_of(v) end
  if k == "dec" then
    if value.s then return value.s end
    if v == floor(v) then return format("%.0f", v) end
    if is_dyadic(v) then return (format("%.20f", v):gsub("0+$", "")) end
  end
  stop("This dissector cannot convert the number " .. tostring(v) .. " to a string")
end

-- The value as a Lua number, for arithmetic.
local function number_of(value)
  if type(value.v) == "string" then
    stop("This dissector cannot calculate with the integer " .. value.v .. ", which is too large")
  end
  if value.s then stop("This dissector cannot calculate with the decimal " .. value.s) end
  return value.v
end

-- An error if the result of integer arithmetic is not exact.
local function exact(v)
  if v <= -EXACT or v >= EXACT then stop("An integer in an expression is too large for this dissector") end
  return v + 0
end

local function less_digits(a, b)
  local na, nb = a:sub(1, 1) == "-", b:sub(1, 1) == "-"
  if na ~= nb then return na end
  if na then a, b = b:sub(2), a:sub(2) end
  if #a ~= #b then return #a < #b end
  return a < b
end

-- Compares two strings by their bytes. The operator < uses the locale.
local function less_bytes(a, b)
  for i = 1, math.min(#a, #b) do
    local x, y = byte(a, i), byte(b, i)
    if x ~= y then return x < y end
  end
  return #a < #b
end

-- Compares two numbers: returns whether they are equal, and whether the first is smaller.
local function compare_numbers(a, b)
  local x, y = a.v, b.v
  if type(x) == "string" or type(y) == "string" then
    if a.k == "int" and b.k == "int" then
      x, y = digits_of(x), digits_of(y)
      return x == y, less_digits(x, y)
    end
    x, y = tonumber(x), tonumber(y)
  end
  if a.s or b.s then stop("This dissector cannot compare the decimal " .. (a.s or b.s)) end
  if x == y and (a.k == "dec" or b.k == "dec") and x ~= floor(x) and not is_dyadic(x) then
    stop("This dissector cannot compare decimals that are almost equal")
  end
  return x == y, x < y
end

local function compare(op, a, b)
  local equal, less
  if NUMERIC[a.k] and NUMERIC[b.k] then
    equal, less = compare_numbers(a, b)
  elseif a.k ~= b.k then
    stop("Values of the types " .. a.k .. " and " .. b.k .. " cannot be compared")
  elseif a.k == "bool" then
    equal, less = a.v == b.v, not a.v and b.v
  elseif a.k == "hex" and op ~= "eq" and op ~= "ne" then
    stop("Values of the type xs:hexBinary have no order")
  else
    equal, less = a.v == b.v, less_bytes(a.v, b.v)
  end
  if op == "eq" then return equal end
  if op == "ne" then return not equal end
  if op == "lt" then return less end
  if op == "le" then return less or equal end
  -- A comparison with NaN is false.
  local ordered = a.v == a.v and b.v == b.v
  if op == "gt" then return ordered and not less and not equal end
  return ordered and not less
end

-- The least and the greatest value of each integer type.
local RANGES = {
  byte = { -128, 127 }, short = { -32768, 32767 }, int = { -2147483648, 2147483647 },
  long = { "-9223372036854775808", "9223372036854775807" },
  unsignedByte = { 0, 255 }, unsignedShort = { 0, 65535 }, unsignedInt = { 0, 4294967295 },
  unsignedLong = { 0, "18446744073709551615" }, nonNegativeInteger = { 0 }, integer = {},
}

local function check_range(value, type_name)
  local range = RANGES[type_name]
  if range[1] and compare("lt", value, int(range[1])) or range[2] and compare("gt", value, int(range[2])) then
    fail(to_string(value) .. " is out of range for xs:" .. type_name)
  end
  return value
end

-- Reads an integer in its lexical form.
local function parse_integer(s)
  local sign, digits = s:match("^%s*([+-]?)0*(%d+)%s*$")
  if not digits then return nil end
  local v = tonumber(digits) + 0.0
  if sign == "-" then
    if v < EXACT then return int(-v + 0) end
    return int("-" .. digits)
  end
  return int(v < EXACT and v or digits)
end

-- Reads a decimal in its lexical form.
local function parse_decimal(s)
  local sign, whole, point, fraction = s:match("^%s*([+-]?)(%d*)(%.?)(%d*)%s*$")
  if not sign or whole .. fraction == "" then return nil end
  whole, fraction = whole:gsub("^0+", ""), fraction:gsub("0+$", "")
  local digits = (whole == "" and "0" or whole) .. (fraction == "" and "" or point .. fraction)
  if sign == "-" and digits ~= "0" then digits = "-" .. digits end
  local v = tonumber(digits)
  local is_exact = v > -EXACT and v < EXACT and (fraction == "" or is_dyadic(v))
  if is_exact and to_string(dec(v)) == digits then return dec(v) end
  return { k = "dec", v = v, s = digits }
end

local DOUBLES = {
  INF = huge, ["+INF"] = huge, Infinity = huge, ["+Infinity"] = huge, ["-INF"] = -huge, ["-Infinity"] = -huge,
  NaN = huge - huge,
}

-- Reads a floating point number in its lexical form.
local function parse_double(s)
  s = s:match("^%s*(.-)%s*$")
  if DOUBLES[s] then return dbl(DOUBLES[s]) end
  local mantissa = s:gsub("[eE][+-]?%d+$", "")
  if not mantissa:find("^[+-]?%d+%.?%d*$") and not mantissa:find("^[+-]?%.%d+$") then return nil end
  return dbl(tonumber((s:gsub("^%+", ""))) + 0.0)
end

local function cannot_convert(value, type_name)
  fail("Cannot convert '" .. to_string(value) .. "' to xs:" .. type_name)
end

local function to_integer(value, type_name)
  if value.k == "bool" then return int(value.v and 1 or 0) end
  if value.k == "str" then return parse_integer(value.v) or cannot_convert(value, type_name) end
  if not NUMERIC[value.k] then cannot_convert(value, type_name) end
  if value.k == "int" then return value end
  local v = number_of(value)
  if v ~= v or v == huge or v == -huge then fail("Cannot convert " .. tostring(v) .. " to xs:" .. type_name) end
  return int(exact(v < 0 and ceil(v) or floor(v)))
end

-- Converts a value to an XSD type.
local function cast(value, type_name)
  local k = value.k
  if RANGES[type_name] then return check_range(to_integer(value, type_name), type_name) end
  if type_name == "string" or type_name == "anyURI" then return str(to_string(value)) end
  if type_name == "boolean" then
    if k == "bool" then return value end
    if k == "str" then
      local s = value.v:match("^%s*(.-)%s*$")
      if s == "true" or s == "1" then return TRUE end
      if s == "false" or s == "0" then return FALSE end
    elseif NUMERIC[k] then
      local v = tonumber(value.v)
      return bool(v ~= 0 and v == v)
    end
  elseif type_name == "hexBinary" then
    if k == "hex" then return value end
    if k == "str" then
      local s = value.v:match("^%s*(%x*)%s*$")
      if s and #s % 2 == 0 then
        return hex((s:gsub("..", function(h) return char(tonumber(h, 16)) end)))
      end
    end
  elseif type_name == "decimal" then
    if k == "dec" then return value end
    if k == "int" and type(value.v) == "number" then return dec(value.v) end
    if k == "bool" then return dec(value.v and 1 or 0) end
    if k == "str" or k == "int" then return parse_decimal(to_string(value)) or cannot_convert(value, type_name) end
    stop("This dissector cannot convert a value of the type " .. k .. " to xs:decimal")
  elseif type_name == "double" then
    if NUMERIC[k] then return dbl(tonumber(value.s or value.v) + 0.0) end
    if k == "bool" then return dbl(value.v and 1.0 or 0.0) end
    if k == "str" then return parse_double(value.v) or cannot_convert(value, type_name) end
    stop("This dissector cannot convert a value of the type " .. k .. " to xs:double")
  else
    stop("This dissector cannot convert values to xs:" .. type_name)
  end
  cannot_convert(value, type_name)
end

-- Expressions ----------------------------------------------------------------------------

-- An expression gives nil (no value), a value, or a list of nodes.

local function has_value(node)
  if node.nilled then fail("The element " .. node.e.name .. " is nil") end
  if node.e.content then fail("The element " .. node.e.name .. " is complex and has no value") end
  if not node.value then fail("The element " .. node.e.name .. " has no value yet") end
  return node.value
end

-- At most one value.
local function one(x)
  if x == nil or x.k then return x end
  if #x == 0 then return nil end
  if #x > 1 then stop("An expression gives more than one element where one value is needed", true) end
  if x[1].k then return x[1] end
  if x[1].nilled and x[1].e.nillable then return nil end
  return has_value(x[1])
end

-- Exactly one value.
local function single(x)
  return one(x) or fail("An expression gives no value where one is needed")
end

local function boolean_of(value)
  if value.k == "bool" then return value.v end
  if value.k == "str" then return value.v ~= "" end
  if NUMERIC[value.k] then return value.v ~= 0 and value.v == value.v end
  return nil
end

-- The effective boolean value.
local function test(x)
  if x == nil then return false end
  if x.k then
    local b = boolean_of(x)
    if b == nil then fail("A value of the type " .. x.k .. " is not a condition") end
    return b
  end
  if #x == 0 then return false end
  local node = x[1]
  if #x > 1 then return true end
  if node.k then return test(node) end
  if node.nilled and node.e.nillable then return false end
  if node.e.content then
    if #node.kids == 0 then has_value(node) end
    return true
  end
  return boolean_of(has_value(node)) ~= false
end

-- The number of nodes and values.
local function count(x)
  if x == nil then return 0 end
  return x.k and 1 or #x
end

local function position_in(index, n)
  local v = single(index)
  if not NUMERIC[v.k] then stop("The index in a path is not a number") end
  v = tonumber(v.v)
  if v == floor(v) and v >= 1 and v <= n then return v end
  return nil
end

-- One step of a path: `reach` adds the nodes that the step reaches from one node to a list.
-- `keys` is the name of the elements that the step selects, or a set of names.
local function step(from, keys, optional, index, reach)
  local out, seen = {}, {}
  for _, node in ipairs(from) do
    local found = {}
    reach(node, function(n)
      if keys == nil or n.e.key == keys or type(keys) == "table" and keys[n.e.key] then found[#found + 1] = n end
    end)
    if index then found = { found[position_in(index, #found)] } end
    for _, n in ipairs(found) do
      if not seen[n] then
        seen[n] = true
        out[#out + 1] = n
      end
    end
  end
  if #out == 0 and not optional then
    stop("The element " .. (type(keys) == "string" and keys or "in a path") .. " does not exist")
  end
  return out
end

local function child(from, keys, optional, index)
  return step(from, keys, optional, index, function(node, add)
    for _, n in ipairs(node.kids) do add(n) end
  end)
end

local function up(from, keys, optional, index)
  return step(from, keys, optional, index, function(node, add)
    if node.parent then add(node.parent) end
  end)
end

local function here(from, keys, optional, index)
  return step(from, keys, optional, index, function(node, add) add(node) end)
end

local function root(keys, optional, index)
  return step({ S.root }, keys, optional, index, function(node, add) add(node) end)
end

local function item(x, index, optional)
  local n = count(x)
  local i = position_in(index, n)
  if not i then
    if optional then return nil end
    fail("An index in an expression is out of range")
  end
  if x.k then return x end
  return x[i].k and x[i] or { x[i] }
end

-- Calculates the default value of a variable. It can depend on variables that come later.
local function calculate_default(id)
  local v = S.vars[id]
  if not v.calculate then return end
  S.vars[id] = { name = v.name }
  local value = cast(single(v.calculate()), v.type)
  S.vars[id] = { name = v.name, value = value, read = S.vars[id].read }
end

local function var(id)
  calculate_default(id)
  local v = S.vars[id]
  if not v.value then stop("The variable " .. v.name .. " has no value") end
  if not v.read then S.vars[id] = { name = v.name, value = v.value, set = v.set, read = true } end
  return v.value
end

local function cmp(op, a, b)
  a, b = one(a), one(b)
  if not a or not b then return nil end
  return bool(compare(op, a, b))
end

-- Arithmetic of integers that are too large for a Lua number. The functions with the suffix
-- `_digits` get strings of digits without a sign, and give strings that can have leading zeros.

local LIMB = 10000000

-- The groups of seven digits of an integer, the least significant one first.
local function limbs(digits)
  local out = {}
  for i = #digits, 1, -7 do out[#out + 1] = tonumber(sub(digits, math.max(1, i - 6), i)) + 0.0 end
  return out
end

local function from_limbs(list)
  local out = {}
  for i = #list, 1, -1 do out[#out + 1] = format("%07.0f", list[i]) end
  return table.concat(out)
end

-- a + sign * b. If the sign is -1, `a` must not be less than `b`.
local function add_digits(a, b, sign)
  local x, y, out, carry = limbs(a), limbs(b), {}, 0
  for i = 1, math.max(#x, #y) do
    local v = (x[i] or 0) + sign * (y[i] or 0) + carry
    carry = floor(v / LIMB)
    out[i] = v - carry * LIMB
  end
  out[#out + 1] = carry
  return from_limbs(out)
end

local function multiply_digits(a, b)
  local x, y, out = limbs(a), limbs(b), {}
  for i = 1, #x + #y do out[i] = 0 end
  for i = 1, #x do
    local carry = 0
    for j = 1, #y do
      local v = out[i + j - 1] + x[i] * y[j] + carry
      carry = floor(v / LIMB)
      out[i + j - 1] = v - carry * LIMB
    end
    out[i + #y] = out[i + #y] + carry
  end
  return from_limbs(out)
end

local function without_zeros(digits) return digits:match("^0*(%d+)$") end

-- The quotient and the remainder, by long division.
local function divide_digits(a, b)
  local quotient, rest = {}, "0"
  for d in a:gmatch("%d") do
    rest = without_zeros(rest .. d)
    local n = 0
    while not less_digits(rest, b) do
      rest, n = without_zeros(add_digits(rest, b, -1)), n + 1
    end
    quotient[#quotient + 1] = n
  end
  return table.concat(quotient), rest
end

local function calculate_digits(op, a, b)
  local sign_a, x = digits_of(a):match("^(-?)(%d+)$")
  local sign_b, y = digits_of(b):match("^(-?)(%d+)$")
  if op == "mul" then return (sign_a == sign_b and "" or "-") .. multiply_digits(x, y) end
  if op == "idiv" or op == "mod" then
    local quotient, rest = divide_digits(x, y)
    if op == "mod" then return sign_a .. rest end
    return (sign_a == sign_b and "" or "-") .. quotient
  end
  if op == "sub" then sign_b = sign_b == "" and "-" or "" end
  if sign_a == sign_b then return sign_a .. add_digits(x, y, 1) end
  if less_digits(x, y) then return sign_b .. add_digits(y, x, -1) end
  return sign_a .. add_digits(x, y, -1)
end

local function calculate_integers(op, a, b)
  if b == 0 and (op == "idiv" or op == "mod") then fail("Division by zero") end
  if type(a) == "number" and type(b) == "number" then
    a, b = a + 0.0, b + 0.0
    local r
    if op == "add" then r = a + b
    elseif op == "sub" then r = a - b
    elseif op == "mul" then r = a * b
    elseif op == "mod" then r = fmod(a, b)
    else r = (a - fmod(a, b)) / b end
    if r > -EXACT and r < EXACT then return int(r + 0) end
  end
  return parse_integer(calculate_digits(op, a, b))
end

local RANK = { "int", "dec", "flt", "dbl", int = 1, dec = 2, flt = 3, dbl = 4 }

-- Exact arithmetic of numbers that are not xs:float or xs:double.
local ARITHMETIC = {
  add = function(x, y) return x + y end,
  sub = function(x, y) return x - y end,
  mul = function(x, y) return x * y end,
  mod = fmod,
}

local function calc(op, a, b)
  a, b = one(a), one(b)
  if not a or not b then return nil end
  if not NUMERIC[a.k] or not NUMERIC[b.k] then stop("An operand of an arithmetic operator is not a number") end
  local kind = RANK[math.max(RANK[a.k], RANK[b.k])]
  if kind == "int" and op ~= "div" then return calculate_integers(op, a.v, b.v) end
  if kind == "flt" then stop("This dissector cannot calculate with xs:float values") end
  local x, y
  if kind == "dbl" then
    x, y = tonumber(a.s or a.v) + 0.0, tonumber(b.s or b.v) + 0.0
    if op == "div" then return dbl(x / y) end
    if op ~= "idiv" then return dbl(ARITHMETIC[op](x, y)) end
    if x ~= x or y ~= y or x == huge or x == -huge then fail("The operands of idiv are not finite") end
  else
    x, y = number_of(a) + 0.0, number_of(b) + 0.0
  end
  if y == 0 and (op == "div" or op == "idiv" or op == "mod") then fail("Division by zero") end
  if op == "idiv" then
    local q = x / y
    if kind ~= "dbl" then q = (x - fmod(x, y)) / y end
    return int(exact(q < 0 and ceil(q) or floor(q)))
  end
  local whole = x == floor(x) and y == floor(y)
  if op == "div" then
    if whole and fmod(x, y) == 0 then return dec(x / y + 0) end
    if not whole or x >= 2 ^ 50 or x <= -2 ^ 50 then stop("This dissector cannot divide these numbers exactly") end
    return dec(x / y)
  end
  local r = ARITHMETIC[op](x, y)
  if whole then return { k = kind, v = exact(r) } end
  if op == "mul" and not (is_dyadic(x * 1024) and is_dyadic(y * 1024) and is_dyadic(r))
    or not (is_dyadic(x) and is_dyadic(y)) then
    stop("This dissector cannot calculate with these decimals exactly")
  end
  return dec(r)
end

local function neg(x)
  x = one(x)
  if not x then return nil end
  if not NUMERIC[x.k] then stop("The operand of an arithmetic operator is not a number") end
  if type(x.v) == "string" then return int(x.v:sub(1, 1) == "-" and x.v:sub(2) or "-" .. x.v) end
  if x.k == "dbl" or x.k == "flt" then return { k = x.k, v = -x.v } end
  return { k = x.k, v = -number_of(x) + 0 }
end

local function cond(c, yes, no)
  if test(c) then return yes() end
  return no()
end

-- Functions ------------------------------------------------------------------------------

local function text(x)
  x = one(x)
  return x and to_string(x) or ""
end

local function number_argument(x)
  x = single(x)
  if not NUMERIC[x.k] then stop("An argument of a function is not a number") end
  return x
end

local function whole_argument(x)
  local v = number_of(number_argument(x))
  if v ~= floor(v) then fail("An argument of a function is not an integer") end
  return v
end

local function ascii_only(s, name)
  if s:find("[\128-\255]") then stop("This dissector supports " .. name .. " only for ASCII text") end
  return s
end

local function round_half_up(v)
  if v ~= v or v == huge or v == -huge then return v end
  local f = floor(v)
  return v - f >= 0.5 and f + 1 or f
end

local function round_with(x, f)
  x = one(x)
  if not x then return nil end
  if not NUMERIC[x.k] then stop("An argument of a function is not a number") end
  if x.k == "int" then return x end
  if x.k ~= "dec" and (x.v ~= x.v or x.v == huge or x.v == -huge) then return x end
  return { k = x.k, v = f(number_of(x)) + 0 }
end

-- The number of units in `bits` bits. `value` is the value of the element.
local function in_units(bits, units, value)
  if units == "bits" then return int(bits) end
  if units == "bytes" then return int(ceil(bits / 8)) end
  if not value or value.k ~= "str" then fail("The length in characters is only known for strings") end
  return int(#characters(value.v))
end

local function length_of(x, units, from, to, what)
  if count(x) ~= 1 or x.k then fail("The argument of a length function is not one element") end
  local node = x[1]
  if not node[from] then
    local open = S.parent
    while open do
      if open == node then
        stop("The " .. what .. " length of " .. node.e.name .. " is not known inside of the element", true)
      end
      open = open.parent
    end
    fail("The " .. what .. " length of " .. node.e.name .. " is not known yet")
  end
  return in_units(node[to] - node[from], units, node.value)
end

local function length_facet(value)
  if value.k == "str" then return #characters(value.v) end
  if value.k == "hex" then return #value.v end
  return nil
end

local function equals_one_of(value, list)
  if not list then return true end
  for _, v in ipairs(list) do
    if compare("eq", value, v) then return true end
  end
  return false
end

-- True if the value is valid for the facets of its type.
local function is_valid(facets, value)
  if not facets then return true end
  if facets.unknown then stop("This dissector cannot check the facet " .. facets.unknown) end
  local n = length_facet(value)
  if n and (facets.length and n ~= facets.length or facets.min_length and n < facets.min_length
    or facets.max_length and n > facets.max_length) then
    return false
  end
  if facets.ge and not compare("ge", value, facets.ge) or facets.le and not compare("le", value, facets.le)
    or facets.gt and not compare("gt", value, facets.gt) or facets.lt and not compare("lt", value, facets.lt) then
    return false
  end
  return equals_one_of(value, facets.enum) and equals_one_of(value, facets.fixed)
end

local function bits_argument(x)
  local v = whole_argument(x)
  if v < 0 then stop("This dissector supports bit functions only for numbers that are not negative") end
  return v
end

local function bitwise(a, b, f)
  local x, y, r, place = bits_argument(a), bits_argument(b), 0, 1
  while x > 0 or y > 0 do
    if f(x % 2, y % 2) then r = r + place end
    x, y, place = floor(x / 2), floor(y / 2), place * 2
  end
  return int(r)
end

local F = {}

F.negate = function(x) return bool(not test(x)) end
F.boolean = function(x) return bool(test(x)) end
F.empty = function(x) return bool(count(x) == 0) end
F.exists = function(x) return bool(count(x) > 0) end
F.count = function(x) return int(count(x)) end
F.exactly_one = function(x)
  if count(x) ~= 1 then stop("The argument of fn:exactly-one is not one element") end
  return x
end
F.data = function(x) return one(x) end
F.nilled = function(x)
  if count(x) ~= 1 or x.k then fail("The argument of fn:nilled is not one element") end
  if not x[1].e.nillable then return nil end
  return bool(x[1].nilled)
end
F.error = function(...)
  local parts = {}
  for i = 1, select("#", ...) do parts[i] = text((select(i, ...))) end
  fail("fn:error was called: " .. table.concat(parts, ": "))
end
F.cast = function(x, type_name)
  x = one(x)
  return x and cast(x, type_name)
end
local WIDTHS = {
  byte = 8, short = 16, int = 32, long = 64, unsignedByte = 8, unsignedShort = 16, unsignedInt = 32, unsignedLong = 64,
}
F.construct = function(x, type_name)
  x = single(x)
  local prefix, digits = (x.k == "str" and x.v or ""):match("^%s*([xXbB])(.-)%s*$")
  if not prefix then return cast(x, type_name) end
  -- An integer in hexadecimal or binary digits.
  local radix, width = 16, WIDTHS[type_name] / 4
  if prefix:lower() == "b" then radix, width = 2, WIDTHS[type_name] end
  if digits == "" or digits:find(radix == 16 and "%X" or "[^01]") or #digits > width then
    fail("Cannot convert '" .. x.v .. "' to xs:" .. type_name)
  end
  local v = int(0)
  for d in digits:gmatch(".") do
    v = calculate_integers("add", calculate_integers("mul", v.v, radix).v, tonumber(d, 16))
  end
  return check_range(v, type_name)
end
F.string = function(x) return str(text(x)) end
F.concat = function(...)
  local parts = {}
  for i = 1, select("#", ...) do parts[i] = text((select(i, ...))) end
  return str(table.concat(parts))
end
F.string_length = function(x) return int(#characters(text(x))) end
F.substring = function(x, start, length)
  local chars, out = characters(text(x)), {}
  local first = round_half_up(number_of(number_argument(start)))
  local last = length and first + round_half_up(number_of(number_argument(length))) or huge
  for i, c in ipairs(chars) do
    if i >= first and i < last then out[#out + 1] = c end
  end
  return str(table.concat(out))
end
F.upper_case = function(x) return str(ascii_only(text(x), "fn:upper-case"):upper()) end
F.lower_case = function(x) return str(ascii_only(text(x), "fn:lower-case"):lower()) end
F.contains = function(x, y) return bool(text(x):find(text(y), 1, true)) end
F.starts_with = function(x, y)
  x, y = text(x), text(y)
  return bool(x:sub(1, #y) == y)
end
F.ends_with = function(x, y)
  x, y = text(x), text(y)
  return bool(y == "" or x:sub(-#y) == y)
end
F.substring_before = function(x, y)
  x = text(x)
  local i = x:find(text(y), 1, true)
  return str(i and x:sub(1, i - 1) or "")
end
F.substring_after = function(x, y)
  x, y = text(x), text(y)
  local i = x:find(y, 1, true)
  return str(i and x:sub(i + #y) or "")
end
F.abs = function(x)
  x = one(x)
  if x and NUMERIC[x.k] and compare("lt", x, int(0)) then return neg(x) end
  return round_with(x, function(v) return v end)
end
F.ceiling = function(x) return round_with(x, ceil) end
F.floor = function(x) return round_with(x, floor) end
F.round = function(x) return round_with(x, round_half_up) end
F.occurs_index = function()
  local i = S.index[#S.index]
  if not i then fail("dfdl:occursIndex() is only known inside of an array") end
  return int(i)
end
F.current_position = function(units) return int(units == "bits" and S.pos + 1 or floor(S.pos / 8) + 1) end
F.look_ahead = function(offset, bits)
  offset, bits = whole_argument(offset), whole_argument(bits)
  if offset < 0 or bits < 0 or offset + bits > 512 then stop("dfdlx:lookAhead reads at most 512 bits ahead") end
  if S.pos + offset + bits > S.total then
    fail("dfdlx:lookAhead reads past the end of the data", true)
  end
  return int(integer_at(S.pos + offset, bits, false, false))
end
F.value_length = function(x, units)
  local from = count(x) == 1 and not x.k and not x[1].value_from and "from" or "value_from"
  return length_of(x, units, from == "from" and "content_from" or from, from == "from" and "content_to" or "value_to", "value")
end
F.content_length = function(x, units) return length_of(x, units, "content_from", "content_to", "content") end
F.check_constraints = function(x)
  if count(x) == 0 then return FALSE end
  if count(x) > 1 or x.k then fail("The argument of dfdl:checkConstraints is not one element") end
  local node = x[1]
  if node.e.content or node.nilled then return TRUE end
  return bool(is_valid(node.e.facets, has_value(node)))
end
F.check_range = function(x, low, high, inclusive)
  x, low, high = number_argument(x), number_argument(low), number_argument(high)
  return bool(compare(inclusive and "ge" or "gt", x, low) and compare(inclusive and "le" or "lt", x, high))
end
F.test_bit = function(x, position)
  local v, p = whole_argument(x), whole_argument(position)
  if v < 0 or v > 255 then fail("The first argument of dfdl:testBit is not an xs:unsignedByte") end
  if p < 1 or p > 8 then stop("The position of dfdl:testBit is not in the range 1 to 8") end
  return bool(floor(v / 2 ^ (p - 1)) % 2 == 1)
end
F.bit_and = function(x, y) return bitwise(x, y, function(a, b) return a + b == 2 end) end
F.bit_or = function(x, y) return bitwise(x, y, function(a, b) return a + b >= 1 end) end
F.bit_xor = function(x, y) return bitwise(x, y, function(a, b) return a + b == 1 end) end

-- Regular expressions ----------------------------------------------------------------------

-- A pattern is a function that gets the index of a character of the text and a function `go`
-- for the rest of the pattern. It calls `go` with each possible end of its match, in the order
-- of preference, until the result is not nil. A pattern for one character is a table with the
-- function `has` instead.

-- The text of the current match: `at(i)` gives the character `i`, counted from 0, or nil at
-- the end.
local text

local function open_text(p)
  local chars, ends, bad, count, complete = {}, { [0] = S.pos }, {}, 0, false
  local t = { ends = ends, bad = bad }
  t.at = function(i)
    while count <= i and not complete do
      local c, n = p.decode(ends[count], S.limit)
      if n then
        chars[count], bad[count] = c or REPLACEMENT, not c
        count = count + 1
        ends[count] = ends[count - 1] + n
        if count > 1048576 then stop("This dissector cannot match a pattern with so much text") end
      else
        complete, t.touched_end = true, true
      end
    end
    return chars[i]
  end
  return t
end

-- The code point of a character.
local function code_of(c)
  local a, b, d, f = byte(c, 1, 4)
  if a < 0x80 then return a end
  if a < 0xE0 then return a % 32 * 64 + b % 64 end
  if a < 0xF0 then return (a % 16 * 64 + b % 64) * 64 + d % 64 end
  return ((a % 8 * 64 + b % 64) * 64 + d % 64) * 64 + f % 64
end

local function run(p, i, go)
  if type(p) == "function" then return p(i, go) end
  local c = text.at(i)
  if c and p.has(c) then return go(i + 1) end
  return nil
end

local re = {}

-- One character in the ranges, which are pairs of code points.
re.class = function(ranges)
  local known = {}
  return {
    has = function(c)
      local found = known[c]
      if found == nil then
        local code = code_of(c)
        found = false
        for k = 1, #ranges, 2 do found = found or code >= ranges[k] and code <= ranges[k + 1] end
        known[c] = found
      end
      return found
    end,
  }
end

re.seq = function(list)
  local function from(n, i, go)
    if n > #list then return go(i) end
    return run(list[n], i, function(j) return from(n + 1, j, go) end)
  end
  return function(i, go) return from(1, i, go) end
end

re.any_of = function(list)
  return function(i, go)
    for _, p in ipairs(list) do
      local found = run(p, i, go)
      if found then return found end
    end
    return nil
  end
end

-- The end of the text, or its start.
re.at_end = function(i, go) return not text.at(i) and go(i) or nil end
re.at_start = function(i, go) return i == 0 and go(i) or nil end

-- Repeats a pattern for one character, without recursion.
local function repeat_character(p, min, max, lazy)
  if lazy then
    return function(i, go)
      local n = 0
      while true do
        local found = n >= min and go(i + n)
        if found then return found end
        local c = n < max and text.at(i + n)
        if not c or not p.has(c) then return nil end
        n = n + 1
      end
    end
  end
  return function(i, go)
    local n = 0
    while n < max do
      local c = text.at(i + n)
      if not c or not p.has(c) then break end
      n = n + 1
    end
    for k = n, min, -1 do
      local found = go(i + k)
      if found then return found end
    end
    return nil
  end
end

-- Repeats a pattern `min` to `max` times. Without `max`, there is no upper limit.
re.times = function(p, min, max, lazy)
  max = max or huge
  if type(p) == "table" then return repeat_character(p, min, max, lazy) end
  local function from(n, i, go)
    local function more()
      return n < max and run(p, i, function(j)
        if j == i and n >= min then return nil end
        return from(n + 1, j, go)
      end) or nil
    end
    if n < min then return more() end
    if lazy then return go(i) or more() end
    return more() or go(i)
  end
  return function(i, go) return from(0, i, go) end
end

-- Matches a pattern at the current position. Returns the length of the match in bits, or nil.
-- The second result is true if more data could change the result.
local function match_pattern(p)
  text = open_text(p)
  local ok, last = pcall(run, p.match, 0, function(i)
    if p.ahead and not run(p.ahead, i, function() return true end) then return nil end
    return i
  end)
  if not ok then
    if type(last) == "table" then error(last, 0) end
    stop("This dissector cannot match a pattern: " .. tostring(last))
  end
  if not last then return nil, text.touched_end and S.limit == S.total end
  for i = 0, last - 1 do
    if p.strict and text.bad[i] then fail("The data is not text in the encoding " .. p.encoding) end
  end
  return text.ends[last] - S.pos
end

-- Terms ----------------------------------------------------------------------------------

local parse_term

local function copy(t)
  local out = {}
  for k, v in pairs(t) do out[k] = v end
  return out
end

-- Saves the state, so that the parser can go back.
local function mark()
  return {
    pos = S.pos, lsb = S.lsb, limit = S.limit, parent = S.parent, index = #S.index, vars = copy(S.vars),
    kids = S.parent and #S.parent.kids or 0, warnings = #S.warnings, delimiters = #S.delimiters,
  }
end

local function cut(list, n)
  for i = #list, n + 1, -1 do list[i] = nil end
end

-- Goes back to a saved state, but keeps the position and the nodes. This is what is left to
-- do after an error in a part of the schema.
local function leave(m)
  S.limit, S.parent = m.limit, m.parent
  cut(S.index, m.index)
  cut(S.delimiters, m.delimiters)
end

local function drop_nodes(m)
  if m.parent then cut(m.parent.kids, m.kids) end
end

local function reset(m)
  leave(m)
  drop_nodes(m)
  cut(S.warnings, m.warnings)
  S.pos, S.lsb, S.vars = m.pos, m.lsb, m.vars
end

-- Resolves the nearest point of uncertainty that is not resolved.
local function discriminate()
  for i = #S.points, 1, -1 do
    if not S.points[i].resolved then
      S.points[i].resolved = true
      return
    end
  end
end

-- Runs `f` in a new point of uncertainty. After a parse error that the point catches, the
-- parser goes back and the result is false with the error.
local function attempt(owned, f, ...)
  local m, point = mark(), {}
  S.points[#S.points + 1] = point
  S.owned = owned
  local ok, err = pcall(f, ...)
  S.points[#S.points] = nil
  S.owned = 0
  if ok then return true, m, point end
  if type(err) ~= "table" or not err.parse or point.resolved then error(err, 0) end
  reset(m)
  return false, err
end

local function use_bit_order(lsb)
  lsb = lsb or false
  if lsb ~= S.lsb then
    if S.pos % 8 ~= 0 then stop("The bit order can only change at the start of a byte") end
    S.lsb = lsb
  end
end

-- The leading skip and the alignment of a term.
local function start_term(t)
  if S.pos % 8 == 0 then use_bit_order(t.lsb) end
  if t.skip then skip(t.skip) end
  if t.align then align(t.align) end
  use_bit_order(t.lsb)
end

-- Finds the longest of the literals at the current position. The second result is true if one
-- of them starts at the end of the data.
local function match_literal(literals)
  local start, best, short = S.pos / 8 + 1, nil, false
  for _, l in ipairs(literals) do
    local fits = S.pos + 8 * #l <= S.limit
    if not fits and S.limit == S.total and sub(S.data, start) == sub(l, 1, #S.data - start + 1) then short = true end
    if fits and sub(S.data, start, start + #l - 1) == l and (not best or #l > #best) then best = l end
  end
  return best, short
end

-- True if a terminator in scope is at the position.
local function delimiter_at(pos)
  for i = #S.delimiters, 1, -1 do
    for _, l in ipairs(S.delimiters[i]) do
      if l ~= "" and pos + 8 * #l <= S.limit and sub(S.data, pos / 8 + 1, pos / 8 + #l) == l then return true end
    end
  end
  return false
end

-- The length in bits of the content up to the next terminator in scope, or up to the end of
-- the enclosing element.
local function delimited_length(e)
  local pos = S.pos
  if #S.delimiters > 0 and pos % 8 ~= 0 then
    stop("This dissector cannot search for a terminator from the middle of a byte")
  end
  while not delimiter_at(pos) do
    local c, n = (e.decode or latin1)(pos, S.limit)
    if not n then break end
    if not c and e.strict then fail("The data is not text in the encoding " .. e.encoding) end
    pos = pos + n
  end
  return pos - S.pos
end

local function expect(literals, what, t)
  align(8)
  local found, short = match_literal(literals)
  if found then
    S.pos = S.pos + 8 * #found
  elseif not (what == "terminator" and t.last_terminator_optional and S.pos >= S.total) then
    fail("The " .. what .. " of " .. t.name .. " is missing", short)
  end
end

local function set_variables(t, node)
  for _, s in ipairs(t.sets or {}) do
    local v = S.vars[s.var]
    if v.set then stop("The variable " .. v.name .. " is set twice") end
    if v.read and s.strict then stop("The variable " .. v.name .. " is set after it was read") end
    S.vars[s.var] = { name = v.name, value = cast(single(s.value(node)), s.type), set = true }
  end
end

-- What to do if an assertion or a discriminator is false.
local function refute(a, node, label, short)
  local message = a.message
  if type(message) == "function" then
    local ok, v = pcall(function() return to_string(single(a.message(node))) end)
    if not ok then
      if type(v) ~= "table" or not v.parse then error(v, 0) end
      v = "the message cannot be evaluated: " .. v.message
    end
    message = v
  end
  message = label .. ": " .. message
  if not a.recoverable then fail(message, short) end
  S.warnings[#S.warnings + 1] = { message = message, pos = S.pos, node = node }
end

-- Assertions and discriminators that test the data at the current position.
local function pattern_tests(t)
  for _, a in ipairs(t.patterns or {}) do
    local length, short = match_pattern(a.pattern)
    if length then
      if a.discriminator then discriminate() end
    else
      refute(a, nil, a.discriminator and "Discriminator failed" or "Assertion failed", short)
    end
  end
end

-- Runs `f`. After a parse error, a discriminator that is true still resolves a point of
-- uncertainty.
local function with_discriminators(t, node, f, ...)
  if not t.discriminators then return f(...) end
  local m = mark()
  local ok, err = pcall(f, ...)
  if ok then return end
  if type(err) == "table" and err.parse then
    leave(m)
    for _, d in ipairs(t.discriminators) do
      local evaluated, v = pcall(function() return test(d.test(node)) end)
      if evaluated and v then discriminate() end
    end
  end
  error(err, 0)
end

local function check_assertions(t, node)
  for _, a in ipairs(t.asserts or {}) do
    if not test(a.test(node)) then refute(a, node, "Assertion failed") end
  end
end

local function finish_term(t, node)
  set_variables(t, node)
  check_assertions(t, node)
end

local function check_discriminators(t, node)
  for _, d in ipairs(t.discriminators or {}) do
    local ok, v = pcall(function() return test(d.test(node)) end)
    if not ok then
      if type(v) ~= "table" or v.always then error(v, 0) end
      fail(v.message)
    end
    if v then discriminate() else refute(d, node, "Discriminator failed") end
  end
end

-- Evaluates the length or count of a term.
local function amount(p, node, what)
  if type(p) == "number" then return p end
  local v = single(p(node))
  local ok, n = pcall(function() return cast(v, "unsignedLong").v end)
  if not ok or type(n) == "string" then
    stop("The " .. what .. " is not a number that this dissector can use: " .. to_string(v))
  end
  return n
end

local function is_little(e, node)
  local order = e.little
  if type(order) ~= "function" then return order end
  order = to_string(single(order(node)))
  if order ~= "bigEndian" and order ~= "littleEndian" then stop("'" .. order .. "' is not a byte order") end
  return order == "littleEndian"
end

local function parse_bool(e, node, bits)
  local v = integer_at(S.pos, bits, is_little(e, node), false)
  if v == e.no then return FALSE end
  if e.yes and v ~= e.yes then fail(digits_of(v) .. " is not a value of xs:boolean") end
  return TRUE
end

local function parse_integer_bits(e, node, bits)
  if bits == 0 then fail("The length of a number is zero") end
  if e.min_bits and bits < e.min_bits then fail("A signed number needs at least 2 bits") end
  if e.max_bits and bits > e.max_bits then fail(format("%.0f bits are too many for xs:%s", bits, e.type)) end
  need(bits)
  local v = integer_at(S.pos, bits, is_little(e, node), e.signed)
  if e.type ~= "decimal" then return int(v) end
  if not e.scale then return dec(v) end
  -- The digits with the decimal point.
  local digits = digits_of(v)
  local sign, d = digits:match("^(-?)(%d+)$")
  if e.scale < 0 then
    if d ~= "0" then d = d .. ("0"):rep(-e.scale) end
  else
    d = ("0"):rep(e.scale + 1 - #d) .. d
    d = (d:sub(1, -e.scale - 1) .. "." .. d:sub(-e.scale)):gsub("0+$", ""):gsub("%.$", "")
  end
  digits = (d == "0" and "" or sign) .. d
  return { k = "dec", v = tonumber(digits), s = digits }
end

-- Binary values by kind. A reader gets the element, its node and its length in bits.
local READERS = {
  int = parse_integer_bits,
  bool = parse_bool,
  hex = function(_, _, bits) return hex(bytes_at(S.pos, bits)) end,
  float = function(e, node, bits)
    if bits ~= e.max_bits then stop("The length of a floating point number is wrong") end
    return { k = bits == 32 and "flt" or "dbl", v = float_at(S.pos, bits, is_little(e, node)) }
  end,
}

local function is_one_of(list, x)
  for _, v in ipairs(list) do
    if v == x then return true end
  end
  return false
end

-- The length prefix of an element, in bits.
local function prefixed_bits(e, node)
  local saved = S.parent
  S.parent = node
  local prefix = parse_term(e.prefix, false)
  S.parent = saved
  node.kids[#node.kids] = nil
  node.prefix = prefix
  if not prefix.value then fail("The length prefix has no value") end
  if not is_valid(e.prefix.range, prefix.value) then fail("The length prefix is out of range") end
  local n = amount(function() return prefix.value end, nil, "length prefix")
  if e.includes_prefix then
    n = n - floor((prefix.to - prefix.from) / (e.unit == 1 and 1 or 8))
    if n < 0 then fail("The length prefix is smaller than its own length") end
  end
  return n
end

-- The length of the content of an element in bits, or nil for the content of a complex element
-- that ends where its last child ends. For text
-- in an encoding whose characters have different lengths, the result is a number of
-- characters, and the second result is true.
local function content_length(e, node)
  if e.length then
    local n = amount(e.length, node, "length")
    if e.unit == 0 then return n, true end
    return n * e.unit
  end
  if e.prefix then return prefixed_bits(e, node) * e.unit end
  if e.to_end then return S.limit - S.pos end
  if e.pattern then return match_pattern(e.pattern) or 0 end
  if e.type then return delimited_length(e) end
  return nil
end

-- True if the occurrence of an element must be in the data.
local function is_required(e)
  return not e.occurs or (S.index[#S.index] or huge) <= e.occurs.min
end

-- The rules for content of the length zero (spec 9.4.2). Returns true if the element is
-- complete: it has its default value, or it is an optional element without a value.
local function parse_empty(e, node)
  if not is_required(e) then
    return (e.initiator or e.terminator or e.prefix) and e.type ~= "string" and e.type ~= "hexBinary"
  end
  if not e.default then return false end
  if e.default == "nil" then
    node.nilled = true
  else
    node.value = e.default
  end
  return true
end

local function parse_text(e, node, n, in_characters)
  local start, chars = S.pos, nil
  if in_characters then
    chars, S.pos = decode_characters(e, n)
  else
    need(n)
    chars = decode(e, start + n)
    S.pos = start + n
  end
  node.content_from, node.content_to = start, S.pos
  local raw, first, last = table.concat(chars), 1, #chars
  if e.trim == "right" or e.trim == "both" then
    while last >= first and chars[last] == e.pad do last = last - 1 end
  end
  if e.trim == "left" or e.trim == "both" then
    while first <= last and chars[first] == e.pad do first = first + 1 end
  end
  local value = table.concat(chars, "", first, last)
  local width = e.pad_bits or 0
  node.value_from = start + width * (first - 1)
  node.value_to = math.max(S.pos - width * (#chars - last), node.value_from)
  if e.nil_text and (is_one_of(e.nil_text, value) or is_one_of(e.nil_text, raw))
    or e.nil_char and raw ~= "" and raw == e.nil_char:rep(#chars) then
    node.nilled = true
    return
  end
  if S.pos == start and parse_empty(e, node) then return end
  node.value = str(value)
end

local function parse_binary(e, node, n)
  local start = S.pos
  if (e.nil_bytes or e.nil_byte) and n % 8 == 0 and S.pos + n <= S.limit then
    local bytes = bytes_at(S.pos, n)
    if e.nil_bytes and is_one_of(e.nil_bytes, bytes) or e.nil_byte and n > 0 and bytes == e.nil_byte:rep(n / 8) then
      S.pos = start + n
      node.content_from, node.content_to = start, S.pos
      node.nilled = true
      return
    end
  end
  if n == 0 and parse_empty(e, node) then
    node.content_from, node.content_to = start, start
    return
  end
  if e.read ~= "int" then need(n) end
  local value = READERS[e.read](e, node, n)
  S.pos = start + n
  node.content_from, node.content_to = start, S.pos
  for _, v in ipairs(e.nil_values or {}) do
    if compare("eq", value, v) then
      node.nilled = true
      return
    end
  end
  node.value = value
end

local function parse_complex(e, node, n)
  local start, m = S.pos, mark()
  if e.nil_if_empty and (n == 0 or not n and (S.pos >= S.limit or delimiter_at(S.pos))) then
    node.nilled, node.content_from, node.content_to = true, start, start
    return
  end
  S.parent = node
  if n then
    S.limit = math.min(start + n, S.limit)
    node.content_from, node.content_to = start, start + n
    if e.prefix then node.value_from, node.value_to = start, start + n end
  end
  parse_term(e.content, false)
  leave(m)
  node.value_from, node.value_to = start, S.pos
  if n then
    S.pos = start
    need(n)
    S.pos = start + n
  end
  node.content_from, node.content_to = start, S.pos
end

local function element_body(e, node, initiated, owned)
  if e.calculate then
    node.value = cast(single(e.calculate(node)), e.type)
    node.to = S.pos
    return
  end
  start_term(e)
  pattern_tests(e)
  node.from = S.pos
  if e.initiator then
    expect(e.initiator, "initiator", e)
    if initiated then
      for i = math.max(1, #S.points - owned + 1), #S.points do S.points[i].resolved = true end
    end
  end
  if e.decode then
    if e.must_be_aligned and S.pos % e.text_align ~= 0 then fail("The text is not aligned") end
    align(e.text_align)
  end
  if e.terminator then S.delimiters[#S.delimiters + 1] = e.terminator end
  local n, in_characters = content_length(e, node)
  if e.content then
    parse_complex(e, node, n)
  elseif e.decode then
    parse_text(e, node, n, in_characters)
  else
    parse_binary(e, node, n)
  end
  if e.terminator then
    S.delimiters[#S.delimiters] = nil
    expect(e.terminator, "terminator", e)
  end
  if e.trailing_skip then skip(e.trailing_skip) end
  node.to = S.pos
end

local function parse_element(e, initiated)
  local owned = S.owned
  S.owned = 0
  S.nodes = S.nodes + 1
  if S.nodes > 1000000 then stop("The data has too many elements") end
  local node = { e = e, parent = S.parent, kids = {}, from = S.pos }
  if S.parent then
    S.parent.kids[#S.parent.kids + 1] = node
  else
    S.root = node
  end
  with_discriminators(e, node, element_body, e, node, initiated, owned)
  with_discriminators(e, node, finish_term, e, node)
  check_discriminators(e, node)
  return node
end

local function last_node() return S.parent.kids[#S.parent.kids] end

local function remove_last_node() S.parent.kids[#S.parent.kids] = nil end

-- An element without a value is not part of the tree. Returns false for such an element.
local function parse_occurrence(e, initiated)
  local node = parse_element(e, initiated)
  if e.content or node.value or node.nilled then return true end
  remove_last_node()
  return false
end

-- Parses an array or an optional element.
local function parse_occurrences(e, initiated)
  local o = e.occurs
  local required, most = o.required, o.max
  if o.count then
    -- The expression sees the array as an element that is not there yet.
    required = amount(o.count, { e = e, parent = S.parent, kids = {} }, "number of occurrences")
    most = required
  end
  local depth = #S.index + 1
  local i, index = 0, 0
  while not most or i < most do
    S.index[depth] = index + 1
    local added = true
    if i < required or o.stop then
      local node = parse_element(e, initiated)
      for _, v in ipairs(o.stop or {}) do
        if node.value and compare("eq", node.value, v) then
          remove_last_node()
          S.index[depth] = nil
          return
        end
      end
    else
      local before = S.pos
      local ok, m, point = attempt(S.owned + 1, function() added = parse_occurrence(e, initiated) end)
      if not ok then break end
      if S.pos == before and not point.resolved then
        local first = m.parent and m.parent.kids[m.kids + 1]
        if not (first and first.nilled) then
          drop_nodes(m)
          break
        end
      end
      if S.pos == before and not most then break end
    end
    i = i + 1
    if added then index = index + 1 end
    if S.max_occurs and i > S.max_occurs then
      stop(format("The array %s has more than %.0f occurrences", e.name, S.max_occurs))
    end
  end
  S.index[depth] = nil
end

-- Parses one of the branches of a choice.
local function parse_branches(c, node)
  if c.dispatch then
    local key = to_string(single(c.dispatch(node))):match("^%s*(.-)%s*$")
    if key == "" then stop("The dispatch key of a choice is empty") end
    local branch = c.keys[key]
    if not branch and c.ranges and key:find("^-?%d+$") then
      local v = parse_integer(key)
      for _, r in ipairs(c.ranges) do
        if compare("ge", v, r[1]) and compare("le", v, r[2]) then
          branch = r[3]
          break
        end
      end
    end
    if not branch then fail("No branch of the choice has the key '" .. key .. "'") end
    return parse_term(c.branches[branch], c.initiated)
  end
  local failures, short = {}, false
  for _, b in ipairs(c.branches) do
    local ok, err = attempt(1, parse_term, b, c.initiated)
    if ok then return end
    failures[#failures + 1] = err.message
    short = short or err.short
  end
  fail("No branch of the choice matches: " .. table.concat(failures, "; "), short)
end

local function parse_choice(c, node)
  if not c.length then return parse_branches(c, node) end
  local n = amount(c.length, node, "length of the choice") * c.unit
  need(n)
  local start, limit = S.pos, S.limit
  S.limit = start + n
  parse_branches(c, node)
  S.limit = limit
  S.pos = start + n
end

local function group_body(g, node, initiated, owned)
  start_term(g)
  pattern_tests(g)
  for _, v in ipairs(g.new_variables or {}) do
    local value = v.value and cast(single(v.value(node)), v.type) or S.defaults[v.var]
    S.vars[v.var] = { name = S.vars[v.var].name, value = value }
  end
  set_variables(g, node)
  if g.initiator then
    expect(g.initiator, "initiator", g)
    if initiated then
      for i = math.max(1, #S.points - owned + 1), #S.points do S.points[i].resolved = true end
    end
  end
  if g.terminator then S.delimiters[#S.delimiters + 1] = g.terminator end
  if g.branches then
    parse_choice(g, node)
  else
    for _, t in ipairs(g) do parse_term(t, g.initiated) end
  end
  if g.terminator then
    S.delimiters[#S.delimiters] = nil
    expect(g.terminator, "terminator", g)
  end
  if g.trailing_skip then skip(g.trailing_skip) end
  check_assertions(g, node)
end

local function group_content(g, node, initiated, owned)
  with_discriminators(g, node, group_body, g, node, initiated, owned)
  check_discriminators(g, node)
end

local function parse_group(g, initiated)
  local owned, node = S.owned, S.parent
  S.owned = 0
  if not g.new_variables then return group_content(g, node, initiated, owned) end
  local outer = {}
  for _, v in ipairs(g.new_variables) do outer[v.var] = outer[v.var] or S.vars[v.var] end
  local ok, err = pcall(group_content, g, node, initiated, owned)
  for id, v in pairs(outer) do S.vars[id] = v end
  if not ok then error(err, 0) end
end

parse_term = function(t, initiated)
  if not t.key then return parse_group(t, initiated) end
  if t.occurs then return parse_occurrences(t, initiated) end
  return parse_element(t, initiated)
end

-- Parses `data` from its start. Returns the state of the parse, and the error if there is
-- one. After an error, the tree has the nodes that the parser found before it.
local function parse(schema, data)
  S = {
    data = data, total = 8 * #data, limit = 8 * #data, pos = 0, lsb = false, points = {}, owned = 0, index = {},
    vars = {}, defaults = {}, warnings = {}, delimiters = {}, nodes = 0, max_occurs = schema.max_occurs,
  }
  local ok, err = pcall(function()
    for id, v in ipairs(schema.variables) do S.vars[id] = v end
    for id in ipairs(schema.variables) do
      calculate_default(id)
      S.defaults[id] = S.vars[id].value
    end
    parse_element(schema.root, false)
  end)
  if ok then return S end
  if type(err) ~= "table" then err = { message = "Error in the dissector: " .. tostring(err), pos = S.pos } end
  return S, err
end
