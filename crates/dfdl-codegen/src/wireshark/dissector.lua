-- The dissector: shows the tree of the parser in Wireshark. Without Wireshark, for example in
-- a test, this file returns the parser.

if not Proto then
  return function(data) return parse(schema, data) end
end

local proto = Proto(config.name, config.title)
local malformed = ProtoExpert.new(config.name .. ".expert.malformed", "Malformed data",
  expert.group.MALFORMED, expert.severity.ERROR)
local assertion = ProtoExpert.new(config.name .. ".expert.assertion", "Assertion failed",
  expert.group.PROTOCOL, expert.severity.WARN)
proto.experts = { malformed, assertion }

local fields = {}
for i, e in ipairs(E) do
  local filter = config.name .. "." .. e.field
  if e.show:find("int") then
    e.proto_field = ProtoField[e.show](filter, e.name, base.DEC)
  else
    e.proto_field = ProtoField[e.show](filter, e.name)
  end
  fields[i] = e.proto_field
end
proto.fields = fields

-- The value of a node in the form that the type of its field needs.
local function field_value(e, value)
  if value.k == "int" or value.k == "dec" then
    if e.show == "uint64" then return UInt64.new(digits_of(value.v)) end
    if e.show == "int64" then return Int64.new(digits_of(value.v)) end
    if e.show == "string" then return to_string(value) end
  end
  return value.v
end

local function add_node(tree, buffer, node, last)
  local e = node.e
  local from, to = node.from, node.to or last
  if e.show == "bytes" and node.content_from then from, to = node.content_from, node.content_to end
  local first = floor(from / 8)
  local range = buffer(first, ceil(to / 8) - first)
  local item
  if node.nilled then
    item = tree:add(range, e.name .. ": nil")
  elseif e.content then
    item = tree:add(e.proto_field, range)
  elseif not node.value then
    return
  elseif e.show ~= "bytes" then
    item = tree:add(e.proto_field, range, field_value(e, node.value))
  elseif from % 8 == 0 and to % 8 == 0 and not e.calculate then
    item = tree:add(e.proto_field, range)
  else
    -- These bytes are not whole bytes of the packet.
    item = tree:add(e.proto_field, ByteArray.new(to_hex(node.value.v)):tvb(e.name)())
  end
  if e.calculate then item:set_generated() end
  node.item = item
  if node.prefix then add_node(item, buffer, node.prefix, last) end
  for _, n in ipairs(node.kids) do add_node(item, buffer, n, last) end
end

-- Dissects the message at the start of the buffer. Returns its length in bytes, or nil if it
-- needs more data than the buffer has.
local function dissect(buffer, pinfo, tree)
  local state, err = parse(schema, buffer:raw())
  local is_cut = buffer:reported_len() > buffer:len()
  if err and err.short and pinfo.can_desegment > 0 and not is_cut then return nil end
  local used = err and buffer:len() or ceil(state.pos / 8)
  local item = tree:add(proto, buffer(0, used))
  local root, last = state.root, err and err.pos or state.pos
  if root and root.e.content then
    root.item = item
    for _, n in ipairs(root.kids) do add_node(item, buffer, n, last) end
  elseif root then
    add_node(item, buffer, root, last)
  end
  for _, w in ipairs(state.warnings) do
    (w.node and w.node.item or item):add_proto_expert_info(assertion, w.message)
  end
  if err then
    local where = format(" (at byte %.0f, bit %.0f)", floor(err.pos / 8), err.pos % 8)
    local cause = err.short and is_cut and "The capture does not have the whole packet: " or ""
    item:add_proto_expert_info(malformed, cause .. err.message .. where)
  end
  return used
end

function proto.dissector(buffer, pinfo, tree)
  pinfo.cols.protocol = config.name
  local offset, size, is_stream = 0, buffer:len(), pinfo.can_desegment > 0
  repeat
    local used = dissect(offset == 0 and buffer or buffer(offset):tvb(), pinfo, tree)
    if not used then
      pinfo.desegment_offset = offset
      pinfo.desegment_len = DESEGMENT_ONE_MORE_SEGMENT
      return size
    end
    offset = offset + used
  until not is_stream or used == 0 or offset >= size
  if offset < size then Dissector.get("data"):call(buffer(offset):tvb(), pinfo, tree) end
  return size
end

for name, ports in pairs(config.ports) do
  local dissectors = DissectorTable.get(name)
  for _, port in ipairs(ports) do dissectors:add(port, proto) end
  dissectors:add_for_decode_as(proto)
end
if config.user_link then DissectorTable.get("wtap_encap"):add(wtap["USER" .. config.user_link], proto) end
