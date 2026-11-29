-- Testbench for hoglet67's ElectronULA.vhd (GPL-3.0, github.com/hoglet67/ElectronFpga).
--
-- Plays a script of CPU bus accesses into the ULA and logs the 16 MHz cycle
-- number at which each access completes (every cpu_clken pulse). This is the
-- reference our Rust timing model is compared with (tests/vhdl_cosim.rs).
--
-- Script lines:  AAAA R DD   (hex address, R=1 read / 0 write, hex data)
-- Log lines:     N AAAA R    (cycle number at which the access completed)
library ieee;
use ieee.std_logic_1164.all;
use std.textio.all;
use std.env.all;

entity tb is
    generic (
        script_name : string := "script.txt";
        log_name    : string := "log.txt"
    );
end;

architecture sim of tb is
    signal clk    : std_logic := '0';
    signal addr   : std_logic_vector(15 downto 0) := x"C000";
    signal rw     : std_logic := '1';
    signal din    : std_logic_vector(7 downto 0) := x"00";
    signal dout   : std_logic_vector(7 downto 0);
    signal rst_n  : std_logic := '0';
    signal clken  : std_logic;
    signal irq_n  : std_logic;
    signal done   : boolean := false;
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
            red => open, green => open, blue => open, vsync => open, hsync => open,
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
        file log    : text open write_mode is log_name;
        variable l      : line;
        variable a      : std_logic_vector(15 downto 0);
        variable r      : std_logic;
        variable d      : std_logic_vector(7 downto 0);
        variable c      : character;
        variable cycle  : integer := 0;
        variable last_a : std_logic_vector(15 downto 0) := x"C000";
        variable last_r : std_logic := '1';
        variable ok     : boolean;

        -- Read the next script line into a, r, d.
        procedure next_access is
        begin
            readline(script, l);
            hread(l, a);
            read(l, c);          -- the space
            read(l, c);          -- 0 or 1
            if c = '1' then r := '1'; else r := '0'; end if;
            hread(l, d);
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
                -- The access presented before this pulse has completed.
                write(l, cycle); write(l, ' '); hwrite(l, last_a); write(l, ' ');
                if last_r = '1' then write(l, 1); else write(l, 0); end if;
                writeline(log, l);
                exit when endfile(script);
                next_access;
                addr <= a; rw <= r; din <= d;
                last_a := a; last_r := r;
            end if;
        end loop;
        done <= true;
        wait;
    end process;
end;
