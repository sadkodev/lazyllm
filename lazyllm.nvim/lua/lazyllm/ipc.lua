local M = {}

local pipe
local pending = ""
local recv_callback = nil
local on_accepted = nil

-- LuaJIT (Neovim) is Lua 5.1 — string.pack/unpack don't exist.
-- Manual big-endian u32 encode/decode.
local function pack_u32_be(n)
    return string.char(
        math.floor(n / 0x1000000) % 0x100,
        math.floor(n / 0x10000) % 0x100,
        math.floor(n / 0x100) % 0x100,
        n % 0x100
    )
end

local function unpack_u32_be(str)
    local b1, b2, b3, b4 = string.byte(str, 1, 4)
    return b1 * 0x1000000 + b2 * 0x10000 + b3 * 0x100 + b4
end

-- Simple hex dump for debugging raw bytes
local function hex_dump(str)
    local hex = ""
    for i = 1, math.min(#str, 64) do
        hex = hex .. string.format("%02x", string.byte(str, i))
    end
    return hex
end

function M.connect(socket_path)
    if pipe then pipe:close() end

    pipe = vim.uv.new_pipe(false)
    if not pipe then
        vim.schedule(function()
            vim.notify("LazyLLM: Cannot create pipe", vim.log.levels.ERROR)
        end)
        return
    end

    pipe:connect(socket_path, function(err)
        if err then
            vim.schedule(function()
                vim.notify("LazyLLM: agent not running - socket not found", vim.log.levels.WARN)
            end)
            return
        end

        M.start_read(pipe)

        vim.schedule(function()
            M.send_handshake()
        end)
    end)
end

function M.send_handshake()
    local cwd = vim.fn.getcwd()
    print('[LAZYLLM-DEBUG] send_handshake: cwd=' .. cwd)
    M.send({
        type = "handshake",
        cwd = cwd,
    })
end

function M.start_read(p)
    p:read_start(function(err, data)
        if err then
            print('[LAZYLLM-DEBUG] read_start err=' .. tostring(err))
            vim.schedule(function()
                vim.notify("LazyLLM: Read error: " .. err, vim.log.levels.ERROR)
            end)
            return
        end
        if data then
            print('[LAZYLLM-DEBUG] read_start data_len=' .. tostring(#data))
            pending = pending .. data
            M.process_buffer()
        else
            print('[LAZYLLM-DEBUG] read_start data=nil (EOF?)')
        end
    end)
end

function M.process_buffer()
    while #pending >= 4 do
        local len = unpack_u32_be(pending)
        print('[LAZYLLM-DEBUG] process_buffer: pending=' .. #pending .. ' msg_len=' .. len)
        if #pending < 4 + len then break end

        local payload = pending:sub(5, 4 + len)
        pending = pending:sub(5 + len)

        print('[LAZYLLM-DEBUG] process_buffer: payload hex=' .. hex_dump(payload))

        local ok, msg = pcall(vim.mpack.decode, payload)
        if ok then
            if msg and msg.type then
                print('[LAZYLLM-DEBUG] mpack decode OK type=' .. tostring(msg.type))
            else
                print('[LAZYLLM-DEBUG] mpack decode OK but no type field, msg=' .. vim.inspect(msg))
            end
            if recv_callback then
                vim.schedule(function()
                    recv_callback(msg)
                end)
            else
                print('[LAZYLLM-DEBUG] recv_callback is nil — nowhere to dispatch!')
            end
        else
            print('[LAZYLLM-DEBUG] mpack decode FAILED: ' .. tostring(msg))
        end
    end
end

function M.on_message(callback)
    recv_callback = callback
end

function M.on_accepted(callback)
    on_accepted = callback
end

function M.trigger_accepted()
    print('[LAZYLLM-DEBUG] trigger_accepted called, callback=' .. type(on_accepted))
    if on_accepted then
        vim.schedule(on_accepted)
    else
        print('[LAZYLLM-DEBUG] on_accepted is nil — handshake lost!')
    end
end

function M.send(msg)
    if not pipe then return false end
    local packed = vim.mpack.encode(msg)
    local header = pack_u32_be(#packed)
    print('[LAZYLLM-DEBUG] send: type=' .. tostring(msg.type) .. ' packed_hex=' .. hex_dump(header .. packed))
    pipe:write(header .. packed, function(write_err)
        if write_err then
            vim.schedule(function()
                vim.notify("LazyLLM: Write error: " .. write_err, vim.log.levels.ERROR)
            end)
        end
    end)
    return true
end

function M.disconnect()
    if pipe then
        pipe:close()
        pipe = nil
    end
end

return M
