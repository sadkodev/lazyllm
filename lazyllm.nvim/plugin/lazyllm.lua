local M = {}

function M.setup(opts)
    if M._initialized then
        return
    end
    M._initialized = true

    M.config = vim.tbl_deep_extend("force", M.config, opts or {})
    vim.o.updatetime = M.config.hold_ms

    require("lazyllm.ipc").connect(M.config.socket_path)
    require("lazyllm.rpc").start()

    -- Register on_accepted BEFORE any async handshake can arrive
    require("lazyllm.ipc").on_accepted(function()
        require("lazyllm.events").setup_autocmds(M.config)
    end)
end

return M
LUAEOF'

# Remove debug prints from ipc.lua
cat > /mnt/nvme-1/labs/lazyllm/lazyllm.nvim/lua/lazyllm/ipc.lua << 'LUAEOF'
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
    M.send({
        type = "handshake",
        cwd = cwd,
    })
end

function M.start_read(p)
    p:read_start(function(err, data)
        if err then
            return
        end
        if data then
            pending = pending .. data
            M.process_buffer()
        end
    end)
end

function M.process_buffer()
    while #pending >= 4 do
        local len = unpack_u32_be(pending)
        if #pending < 4 + len then break end

        local payload = pending:sub(5, 4 + len)
        pending = pending:sub(5 + len)

        local ok, msg = pcall(vim.mpack.decode, payload)
        if ok then
            if recv_callback then
                vim.schedule(function()
                    recv_callback(msg)
                end)
            end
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
    if on_accepted then
        vim.schedule(on_accepted)
    end
end

function M.send(msg)
    if not pipe then return false end
    local packed = vim.mpack.encode(msg)
    local header = pack_u32_be(#packed)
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
