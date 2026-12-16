import styled from "@emotion/styled";
import Button from "@mui/material/Button";
import InputBase from "@mui/material/InputBase";
import Paper from "@mui/material/Paper";
import Tooltip from "@mui/material/Tooltip";
import type { OpenDialogOptions } from "main/types";
import React from "react";

import { PathInputMessages as Messages } from "./path_input.messages";

type PathInputProps = {
  onSelect: (filePath: string) => void;
  placeholder?: string;
  value?: string;
  options?: OpenDialogOptions;
  endAdornment?: JSX.Element;
  disabled?: boolean;
  tooltipText?: string;
  /** The button's text (default "Select"). */
  buttonText?: string;
  /** The path is wrong (its file is gone): the box shows red. */
  error?: boolean;
};

export const PathInput = React.forwardRef<HTMLInputElement, PathInputProps>((props, ref) => {
  const { value, placeholder, endAdornment, onSelect, options, disabled, tooltipText, buttonText, error } = props;
  const onClick = async () => {
    const result = await window.launcher.common.showOpenDialog({ properties: ["openFile"], ...options });
    const res = result.filePaths;
    if (result.canceled || res.length === 0) {
      return;
    }
    onSelect(res[0]);
  };
  return (
    <Outer>
      <InputContainer sx={error ? { boxShadow: (theme) => `0 0 0 2px ${theme.palette.error.main}` } : undefined}>
        <CustomInput inputRef={ref} disabled={true} value={value} placeholder={placeholder} />
        {endAdornment}
      </InputContainer>
      <Tooltip title={tooltipText ?? ""}>
        <span>
          <Button color="secondary" variant="contained" onClick={onClick} disabled={disabled}>
            {buttonText ?? Messages.select()}
          </Button>
        </span>
      </Tooltip>
    </Outer>
  );
});

const InputContainer = styled(Paper)`
  padding: 2px;
  display: flex;
  align-items: center;
  width: 400;
  flex: 1;
  margin-right: 10px;
`;

const CustomInput = styled(InputBase)`
  margin-left: 16px;
  margin-right: 16px;
  flex: 1;
  font-size: 14px;
`;
const Outer = styled.div`
  display: flex;
`;
