-- Video testbench for hoglet67's ElectronULA.vhd (GPL-3.0, github.com/hoglet67/ElectronFpga).
--
-- Plays a script of CPU bus accesses into the ULA (set the mode, palette and
-- screen start, then wait while it draws) and logs, for every scanline of
-- 1024 sixteen-MHz cycles, a hash of the red, green and blue outputs. This is
-- what our Rust video model is compared with (tests/vhdl_video.rs).
--
-- Script lines:  AAAA R DD   (hex address, R=1 read / 0 write, hex data)
--                W N         (idle for N CPU cycles: ROM reads at C000)
-- Log lines:     K HASH      (scanline K, K = cycle / 1024)
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;
use std.textio.all;
use std.env.all;

entity tbv is
    generic (
        script_name : string := "script.txt";
        log_name    : string := "log.txt"
    );
end;

architecture sim of tbv is
    signal clk    : std_logic := '0';
    signal addr   : std_logic_vector(15 downto 0) := x"C000";
    signal rw     : std_logic := '1';
    signal din    : std_logic_vector(7 downto 0) := x"00";
    signal dout   : std_logic_vector(7 downto 0);
    signal rst_n  : std_logic := '0';
    signal clken  : std_logic;
    signal irq_n  : std_logic;
    signal done   : boolean := false;
    signal red, green, blue : std_logic_vector(3 downto 0);
begin
    clk <= not clk after 31250 ps when not done else clk;

    ula : entity work.ElectronULA
        generic map (
            IncludeMMC       => false,
            Include32KRAM    => true,
            IncludeVGA       => false,
            IncludeJafaMode7 => false
        )
        port map (
            clk_16M00 => clk, clk_24M00 => '0', clk_ttxt => '0',
            clk_32M00 => clk, clk_33M33 => clk, clk_40M00 => clk,
            clken_ttxt_12M => '0',
            addr => addr, data_in => din, data_out => dout, data_en => open,
            R_W_n => rw, RST_n => rst_n, IRQ_n => irq_n, NMI_n => '1',
            ROM_n => open,
            red => red, green => green, blue => blue, vsync => open, hsync => open,
            sound => open, kbd => "0000",
            SDMISO => '0', SDSS => open, SDCLK => open, SDMOSI => open,
            casIn => '0', casOut => open, caps => open, motor => open,
            rom_latch => open,
            mode_init => "01",            -- RGB, interlaced (alternating 312/313-line fields)
            cpu_clken_out => clken, cpu_clk_out => open,
            turbo => "01",                -- 2 MHz ROM, 1 MHz RAM and I/O, with contention
            turbo_out => open
        );

    driver : process
        file script : text open read_mode is script_name;
        variable l      : line;
        variable a      : std_logic_vector(15 downto 0);
        variable r      : std_logic;
        variable d      : std_logic_vector(7 downto 0);
        variable c      : character;
        variable cycle  : integer := 0;
        variable last_a : std_logic_vector(15 downto 0) := x"C000";
        variable last_r : std_logic := '1';
        variable ok     : boolean;

        variable idle   : integer := 0;
        variable n      : integer;

        function hexval(ch : character) return integer is
        begin
            case ch is
                when '0' to '9' => return character'pos(ch) - character'pos('0');
                when 'A' to 'F' => return character'pos(ch) - character'pos('A') + 10;
                when others     => return character'pos(ch) - character'pos('a') + 10;
            end case;
        end function;

        -- Read the next script line into a, r, d (or start an idle wait).
        procedure next_access is
            variable v : integer;
        begin
            readline(script, l);
            read(l, c);
            if c = 'W' then
                read(l, n);
                idle := n;
                a := x"C000"; r := '1'; d := x"00";
            else
                v := hexval(c);
                for i in 1 to 3 loop
                    read(l, c);
                    v := v * 16 + hexval(c);
                end loop;
                a := std_logic_vector(to_unsigned(v, 16));
                read(l, c);          -- the space
                read(l, c);          -- 0 or 1
                if c = '1' then r := '1'; else r := '0'; end if;
                hread(l, d);
            end if;
        end procedure;
    begin
        -- Reset for a few cycles, as the real machine does at power-on.
        wait until rising_edge(clk);
        wait until rising_edge(clk);
        rst_n <= '1';
        -- The first access.
        next_access;
        addr <= a; rw <= r; din <= d;
        last_a := a; last_r := r;
        cycle := 2;
        loop
            wait until rising_edge(clk);
            cycle := cycle + 1;
            if clken = '1' then
                if idle > 0 then
                    idle := idle - 1;
                end if;
                if idle = 0 then
                    exit when endfile(script);
                    next_access;
                    addr <= a; rw <= r; din <= d;
                end if;
            end if;
        end loop;
        done <= true;
        wait;
    end process;

    -- A hash of the colour outputs for each scanline-sized block of cycles.
    hasher : process
        file log2    : text open write_mode is log_name;
        variable l   : line;
        variable cyc : integer := 0;
        variable acc : integer := 0;
        variable v   : integer;
    begin
        while not done loop
            wait until rising_edge(clk);
            v := 0;
            if red(0) = '1' then v := v + 1; end if;
            if green(0) = '1' then v := v + 2; end if;
            if blue(0) = '1' then v := v + 4; end if;
            acc := (acc * 31 + v) mod 1000003;
            if cyc mod 1024 = 1023 then
                write(l, cyc / 1024); write(l, ' '); write(l, acc);
                writeline(log2, l);
                acc := 0;
            end if;
            cyc := cyc + 1;
        end loop;
        wait;
    end process;
end;
